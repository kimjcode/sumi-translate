//! 語言/路由層：觸發 → 過濾 → 快取/翻譯 → 餵給 Glance 浮窗。
//! 紅線：機密內容永不送出；任何 log 不含剪貼簿內容。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::monitor::{filter, pasteboard};
use crate::providers::{self, Provider};
use crate::router::{self, Routed};
use crate::settings::{Settings, SettingsState};
use crate::windows::glance::{self, Expandable};

pub const STATE_EVENT: &str = "glance://state";
/// 翻譯中的狀態文字（雲端優先 MT 失敗、改用本機翻譯中；review-bridge 20）。
/// 只更新載入畫面的文字，不換狀態、不動 `set_loading` 與閒置計時。
pub const LOADING_NOTE_EVENT: &str = "glance://loading-note";
const CACHE_CAP: usize = 50;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GlanceMsg {
    Loading {
        original: String,
        truncated: bool,
        target_lang: String,
        provider: String,
    },
    Result {
        original: String,
        translated: String,
        detected_source: Option<String>,
        truncated: bool,
        target_lang: String,
        provider: String,
        /// 譯文來源（計畫 2.3／2.5）：ai／ai_unverified／apple／mt。
        origin: router::Origin,
        /// 本機判斷的來源語言（「改用 Apple 翻譯」重翻用）。
        source_lang: String,
        pack_missing: bool,
        /// 雲端優先時 MT 失敗、改用本機翻譯的提示（Q3），譯文下方小字。
        fallback_notice: Option<String>,
    },
    Secret,
    Error {
        message: String,
    },
}

#[derive(Clone, Serialize)]
struct LoadingNote {
    message: String,
}

pub struct PipelineState {
    request_seq: AtomicU64,
    cache: Mutex<Vec<(u64, Routed)>>,
    client: reqwest::Client,
    /// 雲端優先送 MT 用（連線上限 3 秒，Q6）。
    cloud_client: reqwest::Client,
}

impl PipelineState {
    pub fn new() -> Self {
        Self {
            request_seq: AtomicU64::new(0),
            cache: Mutex::new(Vec::new()),
            client: providers::http_client(),
            cloud_client: providers::http_client_cloud_first(),
        }
    }

    fn cache_get(&self, key: u64) -> Option<Routed> {
        let mut cache = self.cache.lock().expect("cache mutex poisoned");
        let idx = cache.iter().position(|(k, _)| *k == key)?;
        let entry = cache.remove(idx);
        let value = entry.1.clone();
        cache.push(entry); // 移到最近使用端
        Some(value)
    }

    fn cache_put(&self, key: u64, value: Routed) {
        let mut cache = self.cache.lock().expect("cache mutex poisoned");
        cache.retain(|(k, _)| *k != key);
        cache.push((key, value));
        if cache.len() > CACHE_CAP {
            cache.remove(0);
        }
    }
}

/// 結果要不要寫入快取：雲端優先時 MT 失敗、退回本機的結果不寫（Q3），網路恢復後再複製同一段會重新走雲端。
fn should_cache(routed: &Routed) -> bool {
    routed.fallback_notice.is_none()
}

/// 快取鍵：把「決定路由結果的設定」納入（同一段文字在不同配對/目標/引擎偏好下結果不同）。
/// 引擎偏好用實際生效的偏好（`router::pref_for`）：填 key、清 key 或改翻譯順序後不會拿到舊結果。
fn cache_key(engine_pref: &str, provider: Provider, routing_sig: &str, text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    engine_pref.hash(&mut h);
    provider.hash(&mut h);
    routing_sig.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

/// 代表當下路由設定的字串簽章，用於快取鍵。
fn routing_signature(settings: &Settings) -> String {
    match settings.lang_mode {
        router::LangMode::Fixed => format!("fixed:{}", settings.target_lang),
        router::LangMode::Pairing => {
            format!("pair:{}>{}", settings.my_lang, settings.counterpart_lang)
        }
    }
}

/// 「有新複製 → 翻譯」的主執行緒處理（讀剪貼簿 → 過濾 → Glance）。
/// 由 monitor 的雙擊分流在主執行緒呼叫（NSPasteboard / 視窗操作都要在主執行緒）。
pub(crate) fn handle_on_main(app: AppHandle) {
    // 計畫 2.8：密碼管理器標成機密／暫時的內容，連讀都不讀，優先於字串樣式判斷。
    if pasteboard::has_secret_marker() {
        log::info!("clipboard is marked concealed/transient, skipping");
        show(&app, GlanceMsg::Secret);
        return;
    }
    if pasteboard::has_file_url() {
        log::info!("clipboard contains file URL(s), ignoring trigger");
        return;
    }
    let Some(raw) = read_clipboard_text() else {
        log::info!("clipboard has no usable text, ignoring trigger");
        return;
    };

    match filter::classify(&raw) {
        filter::Classification::Empty => {}
        filter::Classification::UrlOrPath => {
            log::info!("clipboard is a pure URL/path, skipping");
        }
        filter::Classification::Secret => {
            // 紅線：內容永不送出、永不進 log、也不顯示原文。
            log::info!("clipboard looks like a secret, blocked from sending");
            show(&app, GlanceMsg::Secret);
        }
        filter::Classification::Text { text, truncated } => {
            translate_and_show(&app, text, truncated);
        }
    }
}

/// ⌘↩ 可展開的內容（純邏輯）：有結果帶原文＋譯文；翻譯中也能展開（實機驗收 7.4），
/// 帶原文、譯文空白，由 Workbench 自己翻。機密／錯誤卡片沒有原文可帶 → 不可展開。
/// （翻譯失敗時沿用翻譯中設下的原文，見 `translate_and_show`。）
/// 有結果時一併帶來源與引擎（10.3.2），Workbench 開啟時照樣標示；翻譯中沒有來源。
fn expandable_of(msg: &GlanceMsg) -> Option<Expandable> {
    match msg {
        GlanceMsg::Result { original, translated, target_lang, provider, origin, .. } => Some(Expandable {
            original: original.clone(),
            translated: translated.clone(),
            target_lang: target_lang.clone(),
            origin: Some(*origin),
            engine: provider.clone(),
        }),
        GlanceMsg::Loading { original, target_lang, .. } => Some(Expandable {
            original: original.clone(),
            translated: String::new(),
            target_lang: target_lang.clone(),
            origin: None,
            engine: String::new(),
        }),
        _ => None,
    }
}

fn show(app: &AppHandle, msg: GlanceMsg) {
    // 其餘狀態清掉，避免 ⌘↩ 展開到舊內容。
    match expandable_of(&msg) {
        Some(e) => glance::set_expandable(app, e),
        None => glance::clear_expandable(app),
    }
    // 翻譯中不算閒置（issues #31）：要在 show_at_cursor 開始計時之前設好。
    glance::set_loading(app, matches!(msg, GlanceMsg::Loading { .. }));
    let _ = app.emit_to(glance::GLANCE_LABEL, STATE_EVENT, msg);
    glance::show_at_cursor(app);
}

fn translate_and_show(app: &AppHandle, text: String, truncated: bool) {
    let settings = app.state::<SettingsState>().snapshot();
    let provider = settings.provider;
    let pref = router::pref_for(&settings);
    let state = app.state::<PipelineState>();

    let sig = routing_signature(&settings);
    let key = cache_key(pref.code(), provider, &sig, &text);
    if let Some(hit) = state.cache_get(key) {
        log::info!("cache hit, showing stored translation");
        show(
            app,
            GlanceMsg::Result {
                original: text,
                translated: hit.text,
                detected_source: hit.detected_source,
                truncated,
                target_lang: hit.target_lang,
                provider: hit.engine,
                origin: hit.origin,
                source_lang: hit.source_lang,
                pack_missing: hit.pack_missing,
                fallback_notice: None,
            },
        );
        return;
    }

    // 取 API key（走記憶體快取，第一次才讀 Keychain）。沒 key 也照樣先試 Apple 本機引擎（D14）；
    // 都不能用時 router 回「尚未設定 key」。
    let api_key = app.state::<SettingsState>().api_key(provider);

    // 先作廢還在飛的舊請求，再顯示翻譯中：舊請求的結果／狀態文字不會蓋到這次的畫面。
    let request_id = state.request_seq.fetch_add(1, Ordering::SeqCst) + 1;

    // 配對模式下實際目標要等偵測才知道；loading 標籤先用「我的語言」作暫顯（過場用）。
    let loading_target = match settings.lang_mode {
        router::LangMode::Fixed => settings.target_lang.clone(),
        router::LangMode::Pairing => settings.my_lang.clone(),
    };
    show(
        app,
        GlanceMsg::Loading {
            original: text.clone(),
            truncated,
            target_lang: loading_target,
            // 實際引擎要翻完才知道（D14）；loading 不顯示引擎。
            provider: String::new(),
        },
    );

    let client = if pref == router::EnginePref::CloudFirst { state.cloud_client.clone() } else { state.client.clone() };
    let app2 = app.clone();
    let app3 = app.clone();
    // 雲端優先 MT 失敗、改跑本機時：載入中就換成退回狀態（仍是翻譯中，不動閒置計時）。
    let on_fallback = move |message: String| {
        if app3.state::<PipelineState>().request_seq.load(Ordering::SeqCst) != request_id
            || !glance::is_visible(&app3)
        {
            return;
        }
        let _ = app3.emit_to(glance::GLANCE_LABEL, LOADING_NOTE_EVENT, LoadingNote { message });
    };

    tauri::async_runtime::spawn(async move {
        let outcome =
            run_translation(&settings, pref, provider, &client, api_key.as_deref(), &text, on_fallback).await;
        let state = app2.state::<PipelineState>();
        if state.request_seq.load(Ordering::SeqCst) != request_id {
            return; // 已有更新的觸發，丟棄這筆結果
        }
        match outcome {
            Ok(routed) => {
                if should_cache(&routed) {
                    state.cache_put(key, routed.clone());
                }
                // 使用者已按 Esc 關掉就不要再彈回來；結果已入快取（退回本機的除外）。
                if !glance::is_visible(&app2) {
                    return;
                }
                // ⌘↩ 展開用：記下當下可展開內容（含解析後的目標語言）。
                glance::set_expandable(
                    &app2,
                    Expandable {
                        original: text.clone(),
                        translated: routed.text.clone(),
                        target_lang: routed.target_lang.clone(),
                        origin: Some(routed.origin),
                        engine: routed.engine.clone(),
                    },
                );
                let _ = app2.emit_to(
                    glance::GLANCE_LABEL,
                    STATE_EVENT,
                    GlanceMsg::Result {
                        original: text,
                        translated: routed.text,
                        detected_source: routed.detected_source,
                        truncated,
                        target_lang: routed.target_lang,
                        provider: routed.engine,
                        origin: routed.origin,
                        source_lang: routed.source_lang,
                        pack_missing: routed.pack_missing,
                        fallback_notice: routed.fallback_notice,
                    },
                );
                // 結果出來才開始算閒置（issues #31）。
                glance::set_loading(&app2, false);
                glance::touch_idle(&app2);
            }
            Err(message) => {
                if !glance::is_visible(&app2) {
                    return;
                }
                // 失敗也能 ⌘↩ 展開（實機驗收 7.4）：帶原文、譯文空白，目標用解析後的方向，由 Workbench 重翻。
                let target = router::resolve_direction(&settings, &router::detect_source(&text));
                glance::set_expandable(
                    &app2,
                    Expandable {
                        original: text.clone(),
                        translated: String::new(),
                        target_lang: target,
                        origin: None,
                        engine: String::new(),
                    },
                );
                let _ = app2.emit_to(glance::GLANCE_LABEL, STATE_EVENT, GlanceMsg::Error { message });
                glance::set_loading(&app2, false);
                glance::touch_idle(&app2);
            }
        }
    });
}

/// Glance「改用 Apple 翻譯」（計畫 2.3／2.6）：用同一組方向以 Apple Translation 重翻，並更新 ⌘↩ 展開的內容。
/// 原文是 Glance 剛顯示的那段（已通過機密過濾）。紅線：只 log 字數。
#[tauri::command]
pub async fn glance_use_apple(
    app: AppHandle,
    original: String,
    source_lang: String,
    target_lang: String,
) -> Result<String, String> {
    let started = Instant::now();
    match router::apple_translation_only(&source_lang, &target_lang, &original).await {
        Ok(translated) => {
            log::info!(
                "glance switched to apple-translation: {} chars in {}ms",
                original.chars().count(),
                started.elapsed().as_millis()
            );
            if glance::is_visible(&app) {
                // 來源同步改成 Apple 翻譯（11.A.3），切換後 ⌘↩ 展開才不會標成舊來源。
                glance::set_expandable(
                    &app,
                    Expandable {
                        original,
                        translated: translated.clone(),
                        target_lang,
                        origin: Some(router::Origin::Apple),
                        engine: router::Engine::AppleTranslation.display_name().into(),
                    },
                );
                glance::touch_idle(&app);
            }
            Ok(translated)
        }
        Err(e) => {
            log::warn!("glance switch to apple-translation failed: {}", e.error.log_code());
            Err(e.user_message(providers::Surface::Glance))
        }
    }
}

async fn run_translation(
    settings: &Settings,
    pref: router::EnginePref,
    provider: Provider,
    client: &reqwest::Client,
    api_key: Option<&str>,
    text: &str,
    on_fallback: impl FnOnce(String) + Send + 'static,
) -> Result<Routed, String> {
    // 診斷用：記模式 / 字元數，不記內容（紅線）。引擎選擇的每一步由 router log。
    log::info!(
        "translating (mode={:?}, {} chars, mt_key={}, pref={})",
        settings.lang_mode,
        text.chars().count(),
        api_key.is_some(),
        pref.code()
    );
    let started = Instant::now();
    match router::translate_routed_notify(settings, pref, provider, api_key, client, text, on_fallback).await {
        Ok(routed) => {
            // 紅線：只 log 統計值，不 log 內容。
            log::info!(
                "{} translated {} chars → {} in {}ms",
                routed.engine,
                text.chars().count(),
                routed.target_lang,
                started.elapsed().as_millis()
            );
            Ok(routed)
        }
        Err(e) => {
            log::warn!(
                "translation failed after {}ms: {} via {}",
                started.elapsed().as_millis(),
                match &e.error {
                    providers::ProviderError::Network(msg) => format!("network error: {msg}"),
                    // API 錯誤訊息來自服務端回應（如「Invalid Value」），不含剪貼簿原文。
                    providers::ProviderError::Api { status, message } => {
                        format!("HTTP {status}: {message}")
                    }
                    providers::ProviderError::Parse(msg) => format!("parse error: {msg}"),
                    other => other.log_code().into(),
                },
                e.engine.display_name()
            );
            Err(e.user_message(providers::Surface::Glance))
        }
    }
}

fn read_clipboard_text() -> Option<String> {
    let mut clipboard = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(e) => {
            log::error!("failed to access clipboard: {e}");
            return None;
        }
    };
    match clipboard.get_text() {
        Ok(t) if !t.trim().is_empty() => Some(t),
        // get_text() 對圖片/空剪貼簿會回 Err，一律視為無內容。
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一個可辨識的 Routed（用 text 當標記，方便斷言取回的是哪一筆）。
    fn routed(marker: &str) -> Routed {
        Routed {
            fallback_notice: None,
            text: marker.into(),
            detected_source: None,
            target_lang: "zh-TW".into(),
            engine: "Google".into(),
            origin: router::Origin::Mt,
            source_lang: "en".into(),
            pack_missing: false,
        }
    }

    // ---- cache_get / cache_put（LRU + 容量邊界）----

    #[test]
    fn cache_put_then_get_returns_value() {
        let state = PipelineState::new();
        state.cache_put(1, routed("a"));
        assert_eq!(state.cache_get(1).map(|r| r.text), Some("a".into()));
    }

    #[test]
    fn cache_get_missing_key_is_none() {
        let state = PipelineState::new();
        state.cache_put(1, routed("a"));
        assert!(state.cache_get(99).is_none());
    }

    #[test]
    fn cache_put_same_key_overwrites_not_duplicates() {
        let state = PipelineState::new();
        state.cache_put(1, routed("old"));
        state.cache_put(1, routed("new"));
        assert_eq!(state.cache_get(1).map(|r| r.text), Some("new".into()));
        // retain 去重後只剩一筆，不應在容量計算上重複佔位。
        assert_eq!(state.cache.lock().unwrap().len(), 1);
    }

    #[test]
    fn cache_holds_exactly_cap_without_eviction() {
        let state = PipelineState::new();
        // 放滿 CACHE_CAP 筆，邊界內不應淘汰任何一筆。
        for i in 0..CACHE_CAP as u64 {
            state.cache_put(i, routed(&format!("v{i}")));
        }
        assert_eq!(state.cache.lock().unwrap().len(), CACHE_CAP);
        for i in 0..CACHE_CAP as u64 {
            assert!(state.cache_get(i).is_some(), "key {i} should still be cached");
        }
    }

    #[test]
    fn cache_evicts_oldest_when_over_cap() {
        let state = PipelineState::new();
        // 放 CACHE_CAP + 1 筆：最早放入的 key 0 應被淘汰，其餘保留。
        for i in 0..=CACHE_CAP as u64 {
            state.cache_put(i, routed(&format!("v{i}")));
        }
        assert_eq!(state.cache.lock().unwrap().len(), CACHE_CAP);
        assert!(state.cache_get(0).is_none(), "oldest key 0 should be evicted");
        assert!(state.cache_get(CACHE_CAP as u64).is_some(), "newest key should survive");
    }

    #[test]
    fn cache_get_marks_recently_used_and_protects_from_eviction() {
        let state = PipelineState::new();
        for i in 0..CACHE_CAP as u64 {
            state.cache_put(i, routed(&format!("v{i}")));
        }
        // 觸碰 key 0 → 移到最近使用端，使其不再是下次淘汰對象。
        assert!(state.cache_get(0).is_some());
        // 再放一筆使容量溢出：此時應淘汰「現在最舊」的 key 1，而非剛觸碰的 key 0。
        state.cache_put(CACHE_CAP as u64, routed("overflow"));
        assert!(state.cache_get(0).is_some(), "touched key 0 must survive eviction");
        assert!(state.cache_get(1).is_none(), "key 1 is now oldest and should be evicted");
    }

    // ---- cache_key（碰撞 / 區辨）----

    #[test]
    fn cache_key_is_deterministic() {
        let a = cache_key("auto", Provider::Google, "fixed:zh-TW", "hello");
        let b = cache_key("auto", Provider::Google, "fixed:zh-TW", "hello");
        assert_eq!(a, b);
    }

    #[test]
    fn cache_key_differs_by_provider() {
        let g = cache_key("auto", Provider::Google, "fixed:zh-TW", "hello");
        let d = cache_key("auto", Provider::Deepl, "fixed:zh-TW", "hello");
        assert_ne!(g, d, "不同 provider 同文字不應撞鍵");
    }

    #[test]
    fn cache_key_differs_by_routing_signature() {
        let a = cache_key("auto", Provider::Google, "fixed:zh-TW", "hello");
        let b = cache_key("auto", Provider::Google, "fixed:en", "hello");
        assert_ne!(a, b, "不同路由方向同文字不應撞鍵");
    }

    #[test]
    fn cache_key_differs_by_engine_pref() {
        let a = cache_key("auto", Provider::Google, "fixed:zh-TW", "hello");
        let b = cache_key("apple-fm", Provider::Google, "fixed:zh-TW", "hello");
        assert_ne!(a, b, "不同引擎偏好同文字不應撞鍵");
    }

    #[test]
    fn cache_key_follows_the_effective_engine_pref() {
        // 填 key／清 key、改翻譯順序 → 生效的偏好不同 → 不會拿到舊結果
        let no_key = Settings::default();
        let with_key = Settings { google_key_set: true, ..Settings::default() };
        let local_only = Settings { engine_order: router::EngineOrder::LocalOnly, ..with_key.clone() };
        let k = |s: &Settings| cache_key(router::pref_for(s).code(), s.provider, &routing_signature(s), "hello");
        assert_ne!(k(&no_key), k(&with_key));
        assert_ne!(k(&with_key), k(&local_only));
        // 沒 key 的自動＝本機優先：與手動選本機優先同一個結果
        let local_first = Settings { engine_order: router::EngineOrder::LocalFirst, ..Settings::default() };
        assert_eq!(k(&no_key), k(&local_first));
    }

    #[test]
    fn local_fallback_results_are_not_cached() {
        assert!(should_cache(&routed("google")));
        let fallback = Routed { fallback_notice: Some("連不上 Google，已改用本機翻譯".into()), ..routed("local") };
        assert!(!should_cache(&fallback), "退回本機的結果不寫入快取（Q3）");
    }

    #[test]
    fn cache_key_differs_by_text() {
        let a = cache_key("auto", Provider::Google, "fixed:zh-TW", "hello");
        let b = cache_key("auto", Provider::Google, "fixed:zh-TW", "world");
        assert_ne!(a, b);
    }

    #[test]
    fn cache_key_no_collision_from_field_boundary_shift() {
        // 易撞點：把分隔挪到相鄰欄位。sig+text 串接若無界線，
        // ("ab","c") 與 ("a","bc") 會撞。Hash 對各欄位分別 hash 應能區辨。
        let a = cache_key("auto", Provider::Google, "ab", "c");
        let b = cache_key("auto", Provider::Google, "a", "bc");
        assert_ne!(a, b, "欄位邊界位移不應產生碰撞");
    }

    // ---- routing_signature ----

    #[test]
    fn routing_signature_fixed_uses_target_lang() {
        let mut s = Settings::default();
        s.lang_mode = router::LangMode::Fixed;
        s.target_lang = "ja".into();
        assert_eq!(routing_signature(&s), "fixed:ja");
    }

    #[test]
    fn routing_signature_pairing_uses_both_langs() {
        let mut s = Settings::default();
        s.lang_mode = router::LangMode::Pairing;
        s.my_lang = "zh-TW".into();
        s.counterpart_lang = "en".into();
        assert_eq!(routing_signature(&s), "pair:zh-TW>en");
    }

    #[test]
    fn routing_signature_distinguishes_mode_and_direction() {
        let mut fixed = Settings::default();
        fixed.lang_mode = router::LangMode::Fixed;
        fixed.target_lang = "en".into();

        let mut pairing = Settings::default();
        pairing.lang_mode = router::LangMode::Pairing;
        pairing.my_lang = "en".into();
        pairing.counterpart_lang = "zh-TW".into();

        // 不同模式、以及配對方向反轉，簽章都應不同（餵進 cache_key 才不會互相污染）。
        assert_ne!(routing_signature(&fixed), routing_signature(&pairing));

        let mut reversed = pairing.clone();
        reversed.my_lang = "zh-TW".into();
        reversed.counterpart_lang = "en".into();
        assert_ne!(routing_signature(&pairing), routing_signature(&reversed));
    }

    #[test]
    fn glance_can_expand_while_loading_but_not_secret_or_error() {
        let loading = GlanceMsg::Loading {
            original: "Hello".into(),
            truncated: false,
            target_lang: "zh-TW".into(),
            provider: String::new(),
        };
        let e = expandable_of(&loading).expect("loading can expand");
        assert_eq!((e.original.as_str(), e.translated.as_str(), e.target_lang.as_str()), ("Hello", "", "zh-TW"));
        assert_eq!((e.origin, e.engine.as_str()), (None, ""), "翻譯中沒有來源");
        let result = GlanceMsg::Result {
            original: "Hello".into(),
            translated: "你好".into(),
            detected_source: Some("en".into()),
            truncated: false,
            target_lang: "zh-TW".into(),
            provider: "Apple 翻譯".into(),
            origin: router::Origin::Apple,
            source_lang: "en".into(),
            pack_missing: false,
            fallback_notice: None,
        };
        let e = expandable_of(&result).expect("result can expand");
        assert_eq!((e.original.as_str(), e.translated.as_str(), e.target_lang.as_str()), ("Hello", "你好", "zh-TW"));
        assert_eq!((e.origin, e.engine.as_str()), (Some(router::Origin::Apple), "Apple 翻譯"), "帶來源與引擎（10.3.2）");
        assert_eq!(expandable_of(&GlanceMsg::Secret), None, "機密不可展開");
        assert_eq!(expandable_of(&GlanceMsg::Error { message: "x".into() }), None);
    }
}
