//! Workbench 服務層：展開、重翻（沿用過濾層 + MT）、字典查詢（ECDICT + 查無時單一 AI 字義）。
//! 紅線：不 log 原文/剪貼簿內容；機密內容不送出；key 只在 Keychain。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::Connection;
use serde::Serialize;
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager};

use crate::monitor::filter;
use crate::providers::{self, dictionary::DictLookup, ProviderError};
use crate::router::LangMode;
use crate::settings::{Settings, SettingsState};
use crate::windows::{glance, workbench as wb_window};

pub const INPUT_EVENT: &str = "workbench://input";
// 字典查無 → 單一 AI 字義串流（字典卡只剩這一條 Gemini 路徑）。
pub const DEF_TOKEN_EVENT: &str = "workbench://def-token";
pub const DEF_DONE_EVENT: &str = "workbench://def-done";
pub const DEF_ERROR_EVENT: &str = "workbench://def-error";

/// AI 字義 fallback 的 503/429/網路錯誤重試次數（短退避）。
const DEF_MAX_RETRIES: usize = 2;

/// 串流的「兩次 chunk 之間」閒置上限。不設整體 timeout（避免腰斬長回應），
/// 但首 token 後若連線 stall，read_timeout 會把它轉成 Network 錯誤，而非永遠卡「串流中」。
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Serialize)]
pub struct WorkbenchInput {
    pub original: String,
    pub translated: String,
    pub target_lang: String,
    /// 從 Glance 帶來的譯文來源與引擎（10.3.2）；沒有譯文時是 None／空字串。
    pub origin: Option<crate::router::Origin>,
    pub engine: String,
}

pub struct WorkbenchState {
    input: Mutex<Option<WorkbenchInput>>,
    def_seq: AtomicU64,
    /// 重翻請求序號（M2）：連續編輯時丟棄慢回的舊請求，避免過時譯文蓋掉新的。
    mt_seq: AtomicU64,
    dict_client: reqwest::Client,
    /// 雲端優先送 MT 用（連線上限 3 秒，Q6）。
    cloud_client: reqwest::Client,
    llm_client: reqwest::Client,
    /// ECDICT SQLite 連線（唯讀），首次查詢時 lazy 開啟。
    ecdict: Mutex<Option<Connection>>,
}

impl WorkbenchState {
    pub fn new() -> Self {
        Self {
            input: Mutex::new(None),
            def_seq: AtomicU64::new(0),
            mt_seq: AtomicU64::new(0),
            dict_client: providers::http_client(),
            cloud_client: providers::http_client_cloud_first(),
            // 串流不能套整體 timeout（會在串到一半時被切），只留 connect timeout +
            // read_timeout（每次讀的閒置上限，讀到資料就重置）→ stall 時轉錯不無限掛住。
            llm_client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .read_timeout(STREAM_IDLE_TIMEOUT)
                .build()
                .expect("failed to build LLM HTTP client"),
            ecdict: Mutex::new(None),
        }
    }
}

/// 解析 ECDICT SQLite 路徑：先打包資源目錄，dev 時 fallback 到原始碼樹。
fn ecdict_path(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(p) = app.path().resolve("resources/ecdict.sqlite", BaseDirectory::Resource) {
        if p.exists() {
            return Some(p);
        }
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/ecdict.sqlite");
    dev.exists().then_some(dev)
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WbTranslation {
    Ok {
        translated: String,
        detected_source: Option<String>,
        truncated: bool,
        /// 解析後實際翻成的目標語言（配對模式下由路由決定）。
        target_lang: String,
        /// 譯文來源與引擎名稱（工具列標示用）。
        origin: crate::router::Origin,
        engine: String,
        /// 這就是最終結果（issues #29）：預覽時，完整翻譯也只會得到同一個結果 → 前端不再送完整翻譯。
        /// 完整翻譯一律 true；雲端優先的單段預覽也是 true（Q2）。判斷在路由層（`router::translate_preview`）。
        #[serde(rename = "final")]
        is_final: bool,
        /// 雲端優先時 MT 失敗、改用本機翻譯的提示（Q3），顯示在狀態列。
        notice: Option<String>,
    },
    /// 疑似機密 → 不送出（沿用 P0 過濾層紅線）。
    Secret,
    Empty,
    /// 已被更新的編輯取代（M2）：前端忽略，不回填，避免慢回的舊譯文蓋掉新的。
    Stale,
    /// 中日韓→拉丁語系超過本機長文上限、又不能送 MT（issues #24）：預覽與完整翻譯都直接顯示提示。
    TooLong {
        message: String,
        /// 解析後的目標語言（失敗時方向標示也要正確，實機驗收 7.3）。
        target_lang: String,
    },
    Error {
        message: String,
        /// 解析後的目標語言（失敗時方向標示也要正確，實機驗收 7.3）。
        target_lang: String,
        /// 這次失敗就是最終結果（完整翻譯、或雲端優先的單段預覽）：前端顯示訊息、不再排第二段。
        #[serde(rename = "final")]
        is_final: bool,
    },
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LlmEvent {
    Token { seq: u64, delta: String },
    Done { seq: u64 },
    Error { seq: u64, message: String },
}

// ── Commands ───────────────────────────────────────────────────────────────

/// 帶入內容、關 Glance、開 Workbench。前端按鈕與全域 ⌘↩ 共用此路徑。
fn open_with(app: &AppHandle, input: WorkbenchInput) {
    *app.state::<WorkbenchState>()
        .input
        .lock()
        .expect("workbench input poisoned") = Some(input.clone());
    glance::hide(app, "expand");
    wb_window::show(app);
    // 視窗在啟動時就掛載、之後只 show/hide（React 不重新掛載），所以每次展開都推事件，
    // 讓前端更新內容並清掉殘留的單字卡。
    let _ = app.emit_to(wb_window::WORKBENCH_LABEL, INPUT_EVENT, input);
}

/// Glance「展開」鈕（前端滑鼠點擊）→ 帶入內容開 Workbench。
#[tauri::command]
pub fn open_workbench(
    app: AppHandle,
    original: String,
    translated: String,
    target_lang: String,
    origin: Option<crate::router::Origin>,
    engine: String,
) {
    open_with(&app, WorkbenchInput { original, translated, target_lang, origin, engine });
}

/// 全域 ⌘↩（在 event tap 中觸發，因浮窗拿不到鍵盤焦點）→ 用當下 Glance 內容展開。
pub fn expand_from_glance(app: &AppHandle) {
    if let Some(e) = glance::take_expandable(app) {
        open_with(
            app,
            WorkbenchInput {
                original: e.original,
                translated: e.translated,
                target_lang: e.target_lang,
                origin: e.origin,
                engine: e.engine,
            },
        );
    }
}

/// 空白 ⌘CC（這次沒有新複製）→ 開全空 Workbench 讓使用者自己打字。
/// 原文/譯文皆空，不帶任何上次剪貼簿內容（這正是要消除的困惑）。
pub fn open_blank(app: &AppHandle) {
    let s = app.state::<SettingsState>().snapshot();
    // 目標語言先給設定值；配對模式會在使用者打字、首次翻譯後反映解析方向。
    let target = match s.lang_mode {
        crate::router::LangMode::Fixed => s.target_lang,
        crate::router::LangMode::Pairing => s.my_lang,
    };
    open_with(
        app,
        WorkbenchInput {
            original: String::new(),
            translated: String::new(),
            target_lang: target,
            origin: None,
            engine: String::new(),
        },
    );
}

/// Workbench 前端掛載時讀取帶入的原文 / 譯文。
#[tauri::command]
pub fn get_workbench_input(state: tauri::State<'_, WorkbenchState>) -> Option<WorkbenchInput> {
    state.input.lock().expect("workbench input poisoned").clone()
}

#[tauri::command]
pub fn close_workbench(app: AppHandle) {
    wb_window::hide(&app);
}

/// 重翻模式（計畫 2.9）：打字預覽只用 Apple Translation 快速模式；停頓較久或手動才跑完整路由（含裝置端模型）。
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WbMode {
    Preview,
    Full,
}

/// 「反轉方向」（計畫 2.10，D6 修訂）：配對模式下把這一次的目標固定成使用者選的那一邊。
/// 只改這次用的設定副本、不存回全域設定；只接受配對的兩種語言之一，其餘（含固定模式）忽略。
pub(crate) fn apply_target_override(mut settings: Settings, target: Option<&str>) -> Settings {
    if let Some(t) = target {
        if settings.lang_mode == LangMode::Pairing && (t == settings.my_lang || t == settings.counterpart_lang) {
            settings.lang_mode = LangMode::Fixed;
            settings.target_lang = t.to_string();
        }
    }
    settings
}

/// 編輯原文後重翻：沿用 P0 過濾層（機密內容仍不送出）。
/// `target_override`：Workbench「反轉方向」選定的目標（None＝自動判斷）。
#[tauri::command]
pub async fn workbench_translate(
    app: AppHandle,
    text: String,
    mode: WbMode,
    target_override: Option<String>,
) -> WbTranslation {
    // M2：每次重翻領一個序號；await 回來後若已非最新就回 Stale，前端丟棄。
    // 比照 Glance（pipeline 的 request_seq），避免連續編輯時較早送出、較晚回的請求蓋掉新譯文。
    let seq = app
        .state::<WorkbenchState>()
        .mt_seq
        .fetch_add(1, Ordering::SeqCst)
        + 1;
    let result = match filter::classify(&text) {
        filter::Classification::Empty => WbTranslation::Empty,
        filter::Classification::Secret => WbTranslation::Secret,
        // Workbench 是使用者主動編輯，URL/路徑也照翻（仍經機密過濾，紅線不變）。
        filter::Classification::UrlOrPath => {
            run_mt(&app, text.trim().to_string(), false, mode, target_override.as_deref()).await
        }
        filter::Classification::Text { text, truncated } => {
            run_mt(&app, text, truncated, mode, target_override.as_deref()).await
        }
    };
    if app.state::<WorkbenchState>().mt_seq.load(Ordering::SeqCst) != seq {
        return WbTranslation::Stale;
    }
    result
}

async fn run_mt(
    app: &AppHandle,
    text: String,
    truncated: bool,
    mode: WbMode,
    target_override: Option<&str>,
) -> WbTranslation {
    let settings = app.state::<SettingsState>();
    let snapshot = apply_target_override(settings.snapshot(), target_override);
    let provider = snapshot.provider;
    // 沒 key 也先試 Apple 本機引擎（D14，與 Glance 一致）。
    let api_key = settings.api_key(provider);
    // 引擎偏好依設定與 key 計算（與 Glance 一致）；雲端優先送 MT 用連線上限較短的 client（Q6）。
    let pref = crate::router::pref_for(&snapshot);
    let wb = app.state::<WorkbenchState>();
    let client =
        if pref == crate::router::EnginePref::CloudFirst { wb.cloud_client.clone() } else { wb.dict_client.clone() };
    let error_final = error_is_final(mode, pref, api_key.is_some());
    // 走路由層：配對模式會自動解析方向、依偏好選引擎（與 Glance 一致）。
    let routed = match mode {
        // 雲端優先時預覽就是完整路由（單段，Q2），見 `router::preview_is_full_route`。
        WbMode::Preview => {
            crate::router::translate_preview(&snapshot, pref, provider, api_key.as_deref(), &client, &text).await
        }
        WbMode::Full => {
            crate::router::translate_routed(&snapshot, pref, provider, api_key.as_deref(), &client, &text)
                .await
                .map(|routed| (routed, true))
        }
    };
    match routed {
        Ok((routed, is_final)) => {
            log::info!(
                "workbench {mode:?} re-translated {} chars via {} → {}",
                text.chars().count(),
                routed.engine,
                routed.target_lang
            );
            WbTranslation::Ok {
                translated: routed.text,
                detected_source: routed.detected_source,
                truncated,
                target_lang: routed.target_lang,
                origin: routed.origin,
                engine: routed.engine,
                is_final,
                notice: routed.fallback_notice,
            }
        }
        Err(e) => {
            // 失敗時也回傳解析後的方向（與路由用同一套判斷），Workbench 方向標示才不會停在舊值。
            let target = crate::router::resolve_direction(&snapshot, &crate::router::detect_source(&text));
            wb_error(&e, target, error_final)
        }
    }
}

/// 失敗是不是最終結果（純邏輯）：完整翻譯一律是；預覽只有雲端優先（單段，Q2）時是——
/// 本機優先的預覽失敗不打擾，等停頓後的完整翻譯回報。
fn error_is_final(mode: WbMode, pref: crate::router::EnginePref, has_key: bool) -> bool {
    mode == WbMode::Full || crate::router::preview_is_full_route(pref, has_key)
}

/// 翻譯失敗 → 給 Workbench 的結果（純邏輯）。超過本機長文上限（含雲端失敗後本機也不翻長文）：
/// 預覽也直接顯示提示（不先閃出預覽再報錯）。
fn wb_error(e: &crate::router::RouteError, target_lang: String, is_final: bool) -> WbTranslation {
    let message = e.user_message(providers::Surface::Workbench);
    if e.is_too_long_for_local() {
        WbTranslation::TooLong { message, target_lang }
    } else {
        WbTranslation::Error { message, target_lang, is_final }
    }
}

/// 貼上要不要擋下（純邏輯，10.3.4）：依序看①剪貼簿機密標記、②這次貼上的片段本身像不像機密
/// （`filter::classify`，D3 唯一的規則來源）。只看片段、不看合併後的全文：key 貼進一段文字中間時，
/// 全文不像金鑰，片段才抓得到。log 只記理由，不記內容（紅線）。
fn paste_blocked(marked: bool, pasted: &str) -> bool {
    if marked {
        log::info!("workbench paste: clipboard marked concealed/transient, skipped");
        return true;
    }
    if matches!(filter::classify(pasted), filter::Classification::Secret) {
        log::info!("workbench paste: looks like a secret, skipped");
        return true;
    }
    false
}

/// Workbench 貼上前檢查（實機驗收 7.1、10.3.4）：剪貼簿有沒有密碼管理器的機密標記（Concealed／Transient），
/// 以及貼上的片段是不是像機密的純文字（API key 等沒有標記）。只回傳擋／不擋（紅線：不 log、不回傳內容；
/// 片段只在 App 內部檢查，不外送）。NSPasteboard 要在主執行緒讀。
/// 標記檢查不了（主執行緒沒回應）時當作有標記擋下：寧可這次不貼，也不讓機密進原文框。
#[tauri::command]
pub async fn workbench_paste_check(app: AppHandle, text: String) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    if app
        .run_on_main_thread(move || {
            let _ = tx.send(crate::monitor::pasteboard::has_secret_marker());
        })
        .is_err()
    {
        log::warn!("paste check: main thread unavailable; blocking paste");
        return true;
    }
    let marked = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(1)))
        .await
        .ok()
        .and_then(Result::ok);
    match marked {
        Some(m) => paste_blocked(m, &text),
        None => {
            log::warn!("paste check timed out; blocking paste");
            true
        }
    }
}

/// 點字 → 真字典（第一段，ECDICT 本地英漢，非 LLM）。回傳含「還原後原形(lemma)」+ entry。
/// 查無 entry 由前端走 Gemini fallback。全本地、不送任何東西出去（隱私）。
#[tauri::command]
pub fn dictionary_lookup(app: AppHandle, word: String) -> DictLookup {
    let wb = app.state::<WorkbenchState>();
    let mut guard = wb.ecdict.lock().expect("ecdict mutex poisoned");
    if guard.is_none() {
        match ecdict_path(&app).and_then(|p| providers::dictionary::open(&p).ok()) {
            Some(conn) => *guard = Some(conn),
            None => {
                log::warn!("ecdict.sqlite 找不到——請先跑 `npm run build:dict`");
                return DictLookup {
                    entry: None,
                    lemma: word.trim().to_lowercase(),
                };
            }
        }
    }
    providers::dictionary::lookup(guard.as_ref().unwrap(), &word)
}

/// 503/429/網路錯誤可重試（且必須是「還沒串出任何 token」才安全重試）。
fn is_retryable(e: &ProviderError) -> bool {
    matches!(
        e,
        ProviderError::Network(_) | ProviderError::Api { status: 503 | 429, .. }
    )
}

/// 在 blocking 執行緒池上短退避，不卡 async worker（避免引入 tokio::time 這個依賴）。
async fn backoff(attempt: usize) {
    let ms = 400u64 * (attempt as u64); // 400ms, 800ms…
    let _ = tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(ms));
    })
    .await;
}

/// 字典查無 → 單一 AI 字義串流（字典卡唯一的 Gemini 路徑）。token 經 `workbench://def-*`。
/// 503/429/網路錯誤會自動短退避重試（≤2 次，且僅在尚未串出 token 時），仍失敗才回友善訊息。
#[tauri::command]
pub fn gemini_define(app: AppHandle, word: String, sentence: String, target_lang: String) -> u64 {
    let state = app.state::<WorkbenchState>();
    let seq = state.def_seq.fetch_add(1, Ordering::SeqCst) + 1;

    // 紅線（H2）：字典 fallback 也是一條送外部 API 的出口，必須過機密過濾。
    // 命中 Secret（如貼進含 `api_key=…`／私鑰的設定/log）→ 不送 Gemini，回「已略過」。
    if matches!(filter::classify(&sentence), filter::Classification::Secret) {
        log::info!("AI define: sentence looks like a secret, blocked from sending");
        let _ = app.emit_to(
            wb_window::WORKBENCH_LABEL,
            DEF_ERROR_EVENT,
            LlmEvent::Error {
                seq,
                message: "已略過可能的機密內容".into(),
            },
        );
        return seq;
    }

    let Some(api_key) = app.state::<SettingsState>().llm_api_key() else {
        let _ = app.emit_to(
            wb_window::WORKBENCH_LABEL,
            DEF_ERROR_EVENT,
            LlmEvent::Error {
                seq,
                message: "尚未設定 Gemini API key — 到設定視窗貼上即可".into(),
            },
        );
        return seq;
    };

    let client = state.llm_client.clone();
    let prompt = build_define_prompt(&word, &sentence, &target_lang);
    let app2 = app.clone();

    tauri::async_runtime::spawn(async move {
        let mut attempt = 0;
        let result = loop {
            let mut emitted = false;
            let r = providers::llm::stream_generate(&client, &api_key, &prompt, |delta| {
                emitted = true;
                if app2.state::<WorkbenchState>().def_seq.load(Ordering::SeqCst) != seq {
                    return false; // 已被新查詢取代 → 停止
                }
                let _ = app2.emit_to(
                    wb_window::WORKBENCH_LABEL,
                    DEF_TOKEN_EVENT,
                    LlmEvent::Token { seq, delta: delta.to_string() },
                );
                true
            })
            .await;

            match &r {
                // 只在「尚未串出 token」時重試，避免重複輸出。
                Err(e) if !emitted && attempt < DEF_MAX_RETRIES && is_retryable(e) => {
                    attempt += 1;
                    log::warn!("AI define retry {attempt} (retryable error)");
                    backoff(attempt).await;
                    continue;
                }
                _ => break r,
            }
        };

        if app2.state::<WorkbenchState>().def_seq.load(Ordering::SeqCst) != seq {
            return; // 已被取代，不發 done/error
        }
        match result {
            Ok(()) => {
                let _ = app2.emit_to(wb_window::WORKBENCH_LABEL, DEF_DONE_EVENT, LlmEvent::Done { seq });
            }
            Err(e) => {
                // 診斷：API 錯誤訊息（非使用者內容）；給前端的是友善繁中訊息，不露原始英文。
                log::warn!("AI define failed: {e:?}");
                let _ = app2.emit_to(
                    wb_window::WORKBENCH_LABEL,
                    DEF_ERROR_EVENT,
                    LlmEvent::Error {
                        seq,
                        // 字典卡已標示「AI 字義 · Gemini」；訊息用 Gemini 名稱，
                        // 認證類才會讀成「Gemini API key 無效 — 請到設定檢查或重新貼上」。
                        message: e.user_message_named("Gemini", providers::Surface::Workbench),
                    },
                );
            }
        }
    });

    seq
}

fn lang_name(code: &str) -> &str {
    match code {
        "zh-TW" => "繁體中文",
        "zh-CN" => "简体中文",
        "en" => "English",
        "ja" => "日本語",
        "ko" => "한국어",
        _ => "繁體中文",
    }
}

/// 字典查無時的 AI 字義 prompt：要求一行字典式釋義（含詞性），台灣用語。
fn build_define_prompt(word: &str, sentence: &str, target_lang: &str) -> String {
    let lang = lang_name(target_lang);
    format!(
        "你是英漢字典。用{lang}（台灣用語）給出單字「{word}」在這個句子裡最貼切的簡短意思，\
         像字典釋義一行（可含詞性縮寫，如 n./v./adj.），不要例句、不要文法說明、不要客套。\n\
         句子：{sentence}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairing() -> Settings {
        let mut s = Settings::default();
        s.lang_mode = LangMode::Pairing;
        s.my_lang = "zh-TW".into();
        s.counterpart_lang = "en".into();
        s
    }

    #[test]
    fn override_pins_this_translation_to_the_chosen_side() {
        let s = apply_target_override(pairing(), Some("en"));
        // 中文原文本來會翻成英文、英文原文會翻成繁中；反轉後兩者都固定翻成選定的那邊
        assert_eq!(crate::router::resolve_direction(&s, "en"), "en");
        assert_eq!(crate::router::resolve_direction(&s, "zh"), "en");
        let s = apply_target_override(pairing(), Some("zh-TW"));
        assert_eq!(crate::router::resolve_direction(&s, "zh"), "zh-TW");
    }

    #[test]
    fn no_override_keeps_auto_detection() {
        let s = apply_target_override(pairing(), None);
        assert_eq!(s.lang_mode, LangMode::Pairing);
        assert_eq!(crate::router::resolve_direction(&s, "zh"), "en");
        assert_eq!(crate::router::resolve_direction(&s, "en"), "zh-TW");
    }

    #[test]
    fn override_outside_the_pair_or_in_fixed_mode_is_ignored() {
        let s = apply_target_override(pairing(), Some("ja"));
        assert_eq!(s.lang_mode, LangMode::Pairing);
        let mut fixed = pairing();
        fixed.lang_mode = LangMode::Fixed;
        fixed.target_lang = "ko".into();
        let s = apply_target_override(fixed, Some("en"));
        assert_eq!(s.target_lang, "ko");
    }

    #[test]
    fn reversed_direction_uses_the_new_directions_long_text_limit() {
        // 日文原文：自動判斷翻繁中（上限 500）；反轉成英文後依新方向（上限 300）
        let auto = crate::router::resolve_direction(&apply_target_override(pairing(), None), "ja");
        assert_eq!(auto, "zh-TW");
        assert_eq!(crate::router::fm_max_chars("ja", &auto), 500);
        let flipped = crate::router::resolve_direction(&apply_target_override(pairing(), Some("en")), "ja");
        assert_eq!(flipped, "en");
        assert_eq!(crate::router::fm_max_chars("ja", &flipped), 300);
    }

    #[test]
    fn paste_is_blocked_by_marker_or_secret_looking_text() {
        // 測試用字串皆為明顯假造的樣式（紅線：不可用真 key）
        assert!(paste_blocked(true, "Hello, world."), "有標記一律擋");
        for fake in [
            "AIzaFAKEFAKEFAKEFAKEFAKEFAKEFAKE000",
            "sk-FAKE-not-a-real-key-000",
            "eyJmYWtlIjoxfQ.eyJmYWtlIjoxfQ.ZmFrZXNpZ25hdHVyZQ",
            "API_KEY=fake-value-000",
            "  AIzaFAKEFAKEFAKEFAKEFAKEFAKEFAKE000\n",
        ] {
            assert!(paste_blocked(false, fake), "should block: {fake:?}");
        }
    }

    #[test]
    fn paste_allows_normal_text() {
        for ok in [
            "The city council met on Tuesday.",
            "這是一段中文。",
            "https://example.com/a?b=c",
            "2026-06-12 17:03:11 ERROR failed to connect\n[WARN] retrying (attempt 3/5)",
            "我的 key 是 AIzaFAKEFAKEFAKEFAKEFAKEFAKEFAKE000", // D3／D11：句子裡夾 key 不擋（已接受的取捨）
            "",
        ] {
            assert!(!paste_blocked(false, ok), "should allow: {ok:?}");
        }
    }

    #[test]
    fn failed_translation_still_reports_the_resolved_direction() {
        use crate::router::{Engine, RouteError};
        let timeout = RouteError::new(Engine::AppleTranslation, ProviderError::Timeout);
        match wb_error(&timeout, "en".into(), true) {
            WbTranslation::Error { message, target_lang, is_final } => {
                assert_eq!(target_lang, "en");
                assert!(message.contains("停頓後會自動重試"));
                assert!(is_final);
            }
            _ => panic!("expected Error"),
        }
        let too_long = RouteError::new(Engine::AppleTranslation, ProviderError::TooLongForLocal { local_only: false });
        assert!(matches!(wb_error(&too_long, "en".into(), false), WbTranslation::TooLong { target_lang, .. } if target_lang == "en"));
    }

    #[test]
    fn cloud_first_preview_is_a_single_final_pass() {
        // Q2：雲端優先下停頓 0.4 秒的「預覽」就是完整路由，失敗也是最終結果（不排 1.5 秒第二段）
        use crate::router::EnginePref::*;
        assert!(error_is_final(WbMode::Preview, CloudFirst, true));
        // 本機優先／僅限本機：預覽失敗不打擾，等完整翻譯
        for pref in [LocalFirst, LocalOnly] {
            assert!(!error_is_final(WbMode::Preview, pref, true), "{pref:?}");
            assert!(error_is_final(WbMode::Full, pref, true), "{pref:?}");
        }
        // 設定說有 key、Keychain 卻讀不到：退成本機優先的兩段式
        assert!(!error_is_final(WbMode::Preview, CloudFirst, false));
    }

    #[test]
    fn cloud_failure_with_local_too_long_is_shown_as_too_long() {
        use crate::router::{Engine, RouteError};
        use crate::providers::Provider;
        let e = RouteError {
            local: Some(Box::new(RouteError::new(Engine::AppleTranslation, ProviderError::TooLongForLocal { local_only: false }))),
            ..RouteError::new(Engine::Mt(Provider::Google), ProviderError::Network("offline".into()))
        };
        match wb_error(&e, "en".into(), true) {
            WbTranslation::TooLong { message, .. } => {
                assert_eq!(message, "連不上 Google，本機一次最多翻 500 字 — 請檢查網路或分段處理");
            }
            _ => panic!("expected TooLong"),
        }
    }
}
