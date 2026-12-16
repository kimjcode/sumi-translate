//! 語言/路由層：依設定（固定目標 / 語言配對）解析目標語言並翻譯。
//! 來源語言在本機判斷（決策 C），配對模式「先判斷、只翻一次」；引擎依 D14 順序選擇。
//! 紅線：不在此 log 內容。

use serde::{Deserialize, Serialize};

use crate::providers::apple_translation::{LowLatencyUnsupported, Strategy, LOW_LATENCY_UNSUPPORTED_TTL};
use crate::providers::{self, Provider, ProviderError};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LangMode {
    /// 永遠翻成固定的 `target_lang`（舊行為）。
    Fixed,
    /// 「我的語言 ⇄ 對照語言」雙向；其餘外語 fallback 到我的語言。
    Pairing,
}

impl Default for LangMode {
    fn default() -> Self {
        LangMode::Pairing
    }
}

/// 譯文來源（計畫 2.3／2.5：UI 分開標示「Apple AI」與「Apple 翻譯」；名稱 Kim 2026-12-14 由「AI 譯文」改）。
/// Deserialize：Glance「展開」按鈕把來源帶回後端（10.3.2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// 裝置端模型，已和 Apple Translation 參照比對通過。
    Ai,
    /// 裝置端模型，沒有參照可比對（連 MT key 也沒有才會用）。
    AiUnverified,
    /// Apple Translation。
    Apple,
    /// Google／DeepL。
    Mt,
}

/// 實機評估工具（`--features live-eval`），不屬於 App 功能。
#[cfg(feature = "live-eval")]
#[doc(hidden)]
pub mod live_eval;

/// 設定頁的「翻譯順序」（計畫 2.1；D14 修訂，Kim 2026-12-14 拍板 Q1）。存在設定檔。
/// 舊設定檔沒有這個欄位，靠 `Settings` 的 `#[serde(default)]` 讀成 `Auto`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineOrder {
    /// 有 Google／DeepL key → 雲端優先；沒有 key → 本機優先。
    #[default]
    Auto,
    /// 本機優先：Apple 裝置端模型 → Apple Translation → MT（D14 原本的規則）。
    LocalFirst,
    /// 僅限本機：絕不送 MT。
    LocalOnly,
}

/// 路由層實際用的引擎偏好（由 `effective_pref` 從設定算出；不直接存檔，避免和設定的 `auto` 混淆）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnginePref {
    /// 本機優先（D14 原規則）：Apple 裝置端模型 → Apple Translation → MT（有 key 才有）。
    LocalFirst,
    /// 雲端優先（Kim 2026-12-14）：先送 MT；**任何** MT 錯誤都退回完整的本機流程（當作沒有 key）。
    CloudFirst,
    /// 僅限本機：只走裝置端模型／Apple Translation，**絕不送雲端 MT**。
    LocalOnly,
    /// 只用 Google／DeepL：只走 MT，失敗就報錯，不改用其他引擎。
    #[allow(dead_code)] // 設定頁沒有這個選項（Kim 2026-12-14 三選一），保留路由規則
    Mt,
}

impl EnginePref {
    /// 快取鍵用代號。
    pub fn code(self) -> &'static str {
        match self {
            EnginePref::LocalFirst => "local_first",
            EnginePref::CloudFirst => "cloud_first",
            EnginePref::LocalOnly => "local_only",
            EnginePref::Mt => "mt",
        }
    }

    /// 這次真的拿不到 key（設定說有、Keychain 卻讀不到）時，雲端優先退成本機優先。
    pub fn with_key(self, has_key: bool) -> EnginePref {
        match self {
            EnginePref::CloudFirst if !has_key => EnginePref::LocalFirst,
            p => p,
        }
    }
}

/// 設定的「翻譯順序」＋「有沒有 key」→ 實際生效的偏好（純邏輯；Kim 2026-12-14 Q1、Q7）。
/// DeepL 免費 key 同樣算有 key（Q7）。
pub fn effective_pref(order: EngineOrder, has_key: bool) -> EnginePref {
    match order {
        EngineOrder::Auto if has_key => EnginePref::CloudFirst,
        EngineOrder::Auto | EngineOrder::LocalFirst => EnginePref::LocalFirst,
        EngineOrder::LocalOnly => EnginePref::LocalOnly,
    }
}

/// 依設定算生效的偏好：「有沒有 key」看目前選的 MT 服務的設定旗標（不讀 Keychain）。
pub fn pref_for(settings: &Settings) -> EnginePref {
    effective_pref(settings.engine_order, settings.key_set_flag(settings.provider))
}

/// 路由後的結果：含實際翻成的目標語言（給 UI 顯示用）。
#[derive(Clone)]
pub struct Routed {
    /// 雲端優先時 MT 失敗、改用本機翻譯的提示（Q3／Q4），例如「連不上 Google，已改用本機翻譯」。
    /// 有值的結果**不寫入 Glance 快取**（網路恢復後再複製同一段會重新走雲端）。
    pub fallback_notice: Option<String>,
    pub text: String,
    pub detected_source: Option<String>,
    pub target_lang: String,
    /// 實際翻譯的引擎名稱（給 UI 顯示）。
    pub engine: String,
    pub origin: Origin,
    /// 本機判斷的來源語言（「改用 Apple 翻譯」用同一組方向重翻）。
    pub source_lang: String,
    /// AI 譯文沒經比對的原因是缺語言包（提示「下載語言包可啟用比對防線」）。
    pub pack_missing: bool,
}

/// 取語言碼的「基底語言」：去掉地區、轉小寫。`zh-TW`→`zh`、`EN-US`→`en`、`ZH`→`zh`。
fn base_lang(code: &str) -> String {
    code.split(['-', '_']).next().unwrap_or(code).to_lowercase()
}

/// 配對模式核心決策（純邏輯，可單測）：
/// 已先翻成「我的語言」並拿到偵測來源，是否該改翻成「對照語言」？
/// 規則：偵測到的來源 = 我的語言（基底相同）時 → true（要改翻對照語言）。
/// 其餘（對照語言 / 其他外語 / 偵測不到）→ false（維持我的語言，即 fallback）。
pub fn should_use_counterpart(
    detected: Option<&str>,
    my_lang: &str,
    counterpart: &str,
) -> bool {
    let my = base_lang(my_lang);
    let other = base_lang(counterpart);
    // 我的語言與對照語言基底相同（如 繁中⇄簡中）無法靠偵測分辨方向 → 不改翻，維持固定。
    if my == other {
        return false;
    }
    match detected {
        Some(code) => base_lang(code) == my,
        None => false, // 偵測不到 → fallback 到我的語言
    }
}

// ───────────── 本機判斷來源語言（決策 C，D14）─────────────
// Apple 引擎不會自動偵測來源，所以先在本機判斷、配對模式「先判斷、只翻一次」。
// 文字系統優先：假名→ja、韓文字母→ko、漢字→語法骨架規則（zh／en）；
// 拉丁字母 ≥15 個 → 系統 NaturalLanguage（信心 ≥0.8）；其餘 → en。

/// 語法骨架規則用的英文虛詞。
const EN_FUNCTION_WORDS: &[&str] = &[
    "the", "a", "an", "is", "are", "was", "were", "be", "been", "to", "of", "in", "on", "at", "for",
    "with", "from", "by", "as", "and", "or", "but", "not", "no", "it", "its", "this", "that",
    "these", "those", "i", "you", "he", "she", "we", "they", "my", "your", "our", "their", "me",
    "us", "them", "when", "if", "then", "than", "so", "do", "does", "did", "has", "have", "had",
    "will", "would", "can", "could", "should", "may", "might", "please", "there", "here", "what",
    "which", "who", "how", "why", "all", "some", "any", "like", "just", "also", "still", "about",
    "into", "out", "up",
];

fn is_han(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)
}

fn is_kana(c: char) -> bool {
    ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{31f0}'..='\u{31ff}').contains(&c)
}

fn is_hangul(c: char) -> bool {
    ('\u{ac00}'..='\u{d7af}').contains(&c)
        || ('\u{1100}'..='\u{11ff}').contains(&c)
        || ('\u{3130}'..='\u{318f}').contains(&c)
}

/// 英文 token：英文字母開頭，後接字母／數字／_'’./:-。
fn latin_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        let cont = c.is_ascii_alphanumeric() || "_'’./:-".contains(c);
        if cur.is_empty() {
            if c.is_ascii_alphabetic() {
                cur.push(c);
            }
        } else if cont {
            cur.push(c);
        } else {
            out.push(std::mem::take(&mut cur));
            if c.is_ascii_alphabetic() {
                cur.push(c);
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 識別字（不算英文詞）：含 _ / . : 數字、駝峰，或長度 > 4 的全大寫。
fn is_identifier(t: &str) -> bool {
    let b: Vec<char> = t.chars().collect();
    t.chars().any(|c| "_/.:".contains(c) || c.is_ascii_digit())
        || b.windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())
        || (b.len() > 4
            && b.iter().any(|c| c.is_ascii_alphabetic())
            && !b.iter().any(|c| c.is_ascii_lowercase()))
}

/// 「語法骨架」規則：有漢字且沒有英文虛詞 → 中文；否則比較漢字數和英文詞數（不含識別字）。
pub fn detect_zh_or_en(s: &str) -> &'static str {
    let han = s.chars().filter(|c| is_han(*c)).count();
    if han == 0 {
        return "en";
    }
    let toks = latin_tokens(s);
    let has_function_word = toks.iter().any(|t| {
        let w = t.to_lowercase();
        let w = w.trim_matches(|c| ".,:'’".contains(c));
        EN_FUNCTION_WORDS.contains(&w)
    });
    if !has_function_word {
        return "zh";
    }
    let words = toks.iter().filter(|t| !is_identifier(t)).count();
    if han > words {
        "zh"
    } else {
        "en"
    }
}

/// 先看文字系統：有假名 → ja；有韓文字母 → ko；有漢字 → 語法骨架判 zh／en。
/// 都沒有（拉丁字母等）回 None，交給系統語言辨識。
pub fn detect_by_script(s: &str) -> Option<&'static str> {
    if s.chars().any(is_kana) {
        return Some("ja");
    }
    if s.chars().any(is_hangul) {
        return Some("ko");
    }
    if s.chars().any(is_han) {
        return Some(detect_zh_or_en(s));
    }
    None
}

/// 拉丁字母至少這麼多個才信系統辨識（短詞容易誤判）。
const MIN_LETTERS_FOR_SYSTEM: usize = 15;

/// 來源語言（基底碼，如 "zh"、"en"、"fr"）。純本機，不送任何外部服務。
pub fn detect_source(s: &str) -> String {
    detect_source_with(s, |t| providers::apple_ffi::detect_language(t))
}

/// 同上，系統辨識可注入（單元測試用）。
fn detect_source_with(s: &str, system: impl Fn(&str) -> Option<String>) -> String {
    if let Some(code) = detect_by_script(s) {
        return code.to_string();
    }
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= MIN_LETTERS_FOR_SYSTEM {
        if let Some(code) = system(s) {
            return base_lang(&code);
        }
    }
    "en".to_string()
}

// ───────────── 引擎選擇器（D14，計畫 1.3）─────────────
// 每次翻譯依序嘗試：Apple 裝置端模型 → Apple Translation → MT（有 key 才有）。
// 每一層翻之前先查可用狀態；失敗就換下一層。Glance 與 Workbench 共用。

/// 翻譯引擎。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    AppleFm,
    AppleTranslation,
    Mt(Provider),
}

impl Engine {
    pub fn display_name(&self) -> &'static str {
        match self {
            Engine::AppleFm => providers::apple_fm::NAME,
            Engine::AppleTranslation => providers::apple_translation::NAME,
            Engine::Mt(p) => p.display_name(),
        }
    }

    /// log 用代號。
    fn code(&self) -> &'static str {
        match self {
            Engine::AppleFm => "apple-fm",
            Engine::AppleTranslation => "apple-translation",
            Engine::Mt(Provider::Google) => "google",
            Engine::Mt(Provider::Deepl) => "deepl",
        }
    }
}

/// 某一層沒成功的紀錄。`ran`＝真的送出翻譯（不是在可用狀態檢查就被擋下）。
#[derive(Debug)]
pub struct Attempt {
    pub engine: Engine,
    pub error: ProviderError,
    pub ran: bool,
}

/// 所有引擎都失敗時的錯誤（帶引擎，訊息才講得出是誰、怎麼解）。
#[derive(Debug)]
pub struct RouteError {
    pub engine: Engine,
    pub error: ProviderError,
    /// 雲端優先：雲端（self）先失敗、退回本機也失敗時，本機的原因。訊息以雲端為主（使用者能處理的根本原因），
    /// 本機原因接在後面（10.2.3）。
    pub local: Option<Box<RouteError>>,
}

impl RouteError {
    pub fn new(engine: Engine, error: ProviderError) -> Self {
        RouteError { engine, error, local: None }
    }

    pub fn user_message(&self, surface: providers::Surface) -> String {
        match &self.local {
            None => self.error.user_message_named(self.engine.display_name(), surface),
            Some(local) => self.error.cloud_then_local_message(
                self.engine.display_name(),
                &local.error,
                &local.user_message(surface),
            ),
        }
    }

    /// 結果是「超過本機長文上限」（含雲端失敗後本機也不能翻長文）：Workbench 清掉譯文、顯示提示。
    pub fn is_too_long_for_local(&self) -> bool {
        matches!(self.error, ProviderError::TooLongForLocal { .. })
            || self.local.as_ref().is_some_and(|l| l.is_too_long_for_local())
    }
}

/// 全部失敗時要給使用者看哪一個錯誤（純邏輯，可單測）：
/// 1. 有真的跑過的：有逾時就報逾時（「再按一次 ⌘C 重試」），否則報最後跑的那個。
/// 2. 都沒跑：語言包沒下載（免費、可自己解）優先，其次是「沒設 key」，再其次第一個。
pub fn pick_error(attempts: Vec<Attempt>) -> Option<RouteError> {
    let ran: Vec<usize> = (0..attempts.len()).filter(|&i| attempts[i].ran).collect();
    let chosen = match ran.last() {
        Some(&last) => ran
            .iter()
            .copied()
            .find(|&i| matches!(attempts[i].error, ProviderError::Timeout))
            .unwrap_or(last),
        None => attempts
            .iter()
            .position(|a| matches!(a.error, ProviderError::NotInstalled))
            .or_else(|| attempts.iter().position(|a| matches!(a.error, ProviderError::MissingKey)))
            .unwrap_or(0),
    };
    attempts.into_iter().nth(chosen).map(|a| RouteError::new(a.engine, a.error))
}

/// 依設定與本機判斷的來源，決定 (來源, 目標)。配對模式「先判斷、只翻一次」（決策 C）。
pub fn resolve_direction(settings: &Settings, src: &str) -> String {
    match settings.lang_mode {
        LangMode::Fixed => settings.target_lang.clone(),
        LangMode::Pairing => {
            if should_use_counterpart(Some(src), &settings.my_lang, &settings.counterpart_lang) {
                settings.counterpart_lang.clone()
            } else {
                settings.my_lang.clone()
            }
        }
    }
}

/// 這個偏好要不要預熱裝置端模型：雲端優先時多半用不到，不預熱（省電；代價是退回本機時第一次稍慢）。
fn should_prewarm(pref: EnginePref) -> bool {
    matches!(pref, EnginePref::LocalFirst | EnginePref::LocalOnly)
}

/// 第一下 ⌘C 就預熱裝置端模型（計畫 1.6）。目標猜「最常見的方向」：配對模式＝我的語言
/// （讀外語最常見），固定模式＝固定目標。猜錯只是少了預熱，不影響正確性。
pub fn prewarm(settings: &Settings) {
    if !should_prewarm(pref_for(settings)) {
        return;
    }
    let tgt = match settings.lang_mode {
        LangMode::Fixed => &settings.target_lang,
        LangMode::Pairing => &settings.my_lang,
    };
    providers::apple_fm::prewarm_maybe(tgt);
}

/// 等待上限（計畫 1.4）：依字數動態設定，卡住就快點換下一層。
/// 依據 spike 實測：裝置端模型每字約 6–10 ms、一段 150–300 字約 1.5–2.5 秒；
/// 但模型全系統共用、系統自己的 Apple Intelligence 功能可能插隊讓請求多等幾秒，下限不能太短
/// （逾時時同時跑的 Apple Translation 結果通常已經在手上，多等的只是模型卡住的情況）；
/// Apple Translation highFidelity 一段約 1.2–1.5 秒，閒置後第一次較慢。
/// 公式＝起始＋每字預算，夾在上下限之間（約留 2 倍餘裕）。MT 的上限在 reqwest client（本機優先 10 秒、雲端優先 3 秒，見 `providers::mt_request_timeout`）。
pub fn engine_timeout(engine: Engine, chars: usize) -> std::time::Duration {
    let (base_ms, per_char_ms, min_ms, max_ms) = match engine {
        Engine::AppleFm => (6_000, 15, 6_000, 15_000),
        Engine::AppleTranslation => (3_000, 5, 4_000, 10_000),
        Engine::Mt(_) => (10_000, 0, 10_000, 10_000),
    };
    let ms = (base_ms + per_char_ms * chars as u64).clamp(min_ms, max_ms);
    std::time::Duration::from_millis(ms)
}

/// Apple Translation 依策略的等待上限：lowLatency 照 `engine_timeout`；highFidelity 放寬成
/// 3 秒＋每字 15 ms、上限 12 秒（實機驗收 7.3，Kim 2026-12-14：中翻英 highFidelity 每字約 10–12 ms，
/// 原公式 500 字只等 5.5 秒必逾時；逾時後系統仍在背景翻、重試只會排在後面，#24）。
pub fn apple_translation_timeout(strategy: Strategy, chars: usize) -> std::time::Duration {
    match strategy {
        Strategy::LowLatency => engine_timeout(Engine::AppleTranslation, chars),
        Strategy::HighFidelity => {
            std::time::Duration::from_millis((3_000 + 15 * chars as u64).clamp(4_000, 12_000))
        }
    }
}

/// Apple 兩層的實際呼叫（抽成 trait，單元測試可換成假的）。
pub trait AppleBackend {
    fn ready(&self, engine: Engine, src: &str, tgt: &str) -> Result<(), ProviderError>;
    fn run_fm(&self, src: &str, tgt: &str, text: &str) -> Result<providers::Translation, ProviderError>;
    fn run_at(
        &self,
        strategy: Strategy,
        src: &str,
        tgt: &str,
        text: &str,
    ) -> Result<providers::Translation, ProviderError>;
    /// 「這個語言對 lowLatency 會失敗」的快取。
    fn low_latency_unsupported(&self) -> &LowLatencyUnsupported;
}

/// 正式版：呼叫 providers 的 Apple 引擎。
pub struct SystemApple;

impl AppleBackend for SystemApple {
    fn ready(&self, engine: Engine, src: &str, tgt: &str) -> Result<(), ProviderError> {
        use providers::{apple_fm, apple_translation};
        match engine {
            Engine::AppleFm => apple_fm::fm_target(tgt)
                .ok_or(ProviderError::Unsupported)
                .and_then(|_| apple_fm::ready()),
            Engine::AppleTranslation => apple_translation::ready(src, tgt),
            Engine::Mt(_) => Err(ProviderError::Unsupported),
        }
    }

    fn run_fm(&self, src: &str, tgt: &str, text: &str) -> Result<providers::Translation, ProviderError> {
        let limit = engine_timeout(Engine::AppleFm, text.chars().count());
        providers::apple_fm::translate_blocking(src, tgt, text, limit)
    }

    fn run_at(
        &self,
        strategy: Strategy,
        src: &str,
        tgt: &str,
        text: &str,
    ) -> Result<providers::Translation, ProviderError> {
        let limit = apple_translation_timeout(strategy, text.chars().count());
        providers::apple_translation::translate_blocking(src, tgt, text, strategy, limit)
    }

    fn low_latency_unsupported(&self) -> &LowLatencyUnsupported {
        providers::apple_translation::low_latency_unsupported()
    }
}

/// 注入防線的比對參照（計畫 1.5，3b）：先用 lowLatency（同時跑約 0.24 秒，不拖慢模型）；
/// 失敗就立刻改跑 highFidelity，並記下這個語言對不支援 lowLatency，5 分鐘內直接走 highFidelity（標記會過期，issues #32）。
/// 逾時不記（可能只是這次卡住）。回傳參照與它用的策略；兩種都拿不到回 highFidelity 的錯誤。
fn reference_translation(
    backend: &impl AppleBackend,
    src: &str,
    tgt: &str,
    text: &str,
) -> Result<(providers::Translation, Strategy), ProviderError> {
    let cache = backend.low_latency_unsupported();
    if !cache.contains(src, tgt) {
        match backend.run_at(Strategy::LowLatency, src, tgt, text) {
            Ok(tr) => return Ok((tr, Strategy::LowLatency)),
            Err(ProviderError::Timeout) => log::warn!("apple-translation lowLatency timed out; trying highFidelity"),
            Err(e) => {
                cache.insert(src, tgt);
                log::warn!(
                    "apple-translation lowLatency failed ({}); {src}->{tgt} uses highFidelity for the next {}s",
                    e.log_code(),
                    LOW_LATENCY_UNSUPPORTED_TTL.as_secs()
                );
            }
        }
    }
    backend.run_at(Strategy::HighFidelity, src, tgt, text).map(|tr| (tr, Strategy::HighFidelity))
}

/// 長文（超過 AI 上限）翻繁中用 lowLatency 顯示（Kim 2026-12-14：英翻繁中快速模式可接受、技術文件甚至較準；
/// 中翻英快速模式會造字錯譯，所以只限目標繁中）。lowLatency 不支援的語言對（如法文）沿用參照的做法：
/// 改 highFidelity 並記住。逾時直接回報、不再送 highFidelity：系統一次只翻一個（issues #24），
/// 再送只會排在逾時那段後面。
fn long_text_low_latency(
    backend: &impl AppleBackend,
    src: &str,
    tgt: &str,
    text: &str,
) -> Result<providers::Translation, ProviderError> {
    let cache = backend.low_latency_unsupported();
    if !cache.contains(src, tgt) {
        match backend.run_at(Strategy::LowLatency, src, tgt, text) {
            Ok(tr) => return Ok(tr),
            Err(ProviderError::Timeout) => return Err(ProviderError::Timeout),
            Err(e) => {
                cache.insert(src, tgt);
                log::warn!(
                    "apple-translation lowLatency failed ({}); {src}->{tgt} uses highFidelity for the next {}s",
                    e.log_code(),
                    LOW_LATENCY_UNSUPPORTED_TTL.as_secs()
                );
            }
        }
    }
    backend.run_at(Strategy::HighFidelity, src, tgt, text)
}

/// 裝置端模型這次能不能用：可用狀態＋長文上限。
/// 計畫 1.7b：長文改走 Apple Translation（上限依翻譯方向，見 `fm_max_chars`；逾時的生成
/// 還會在背景拖慢下一次）。Apple Translation 不能用時也不送模型（外部審閱第 8 條，Kim 2026-12-14）：
/// 本機優先＋有 key 走 MT，沒有 key 由 `pick_error` 說原因與解法（缺語言包→下載、舊系統→填 key）。
fn fm_ready(backend: &impl AppleBackend, src: &str, tgt: &str, text: &str) -> Result<(), ProviderError> {
    backend.ready(Engine::AppleFm, src, tgt).and_then(|()| {
        if text.chars().count() > fm_max_chars(src, tgt) {
            Err(ProviderError::Unavailable("too_long"))
        } else {
            Ok(())
        }
    })
}

/// 長文跳過 AI 且目標繁中：完整翻譯只跑 lowLatency（Kim 2026-12-14，見 `long_text_low_latency`），
/// 與 Workbench 預覽是同一種呼叫。目標英文等其他語言的長文、以及模型因其他原因不能用時，維持 highFidelity。
fn long_to_hant(fm_ready: &Result<(), ProviderError>, tgt: &str) -> bool {
    matches!(fm_ready, Err(ProviderError::Unavailable("too_long")))
        && providers::apple_translation::apple_code(tgt) == "zh-Hant"
}

/// Apple 兩層（阻塞，在 blocking 執行緒跑：Apple Translation 不可在主執行緒同步等）。
/// 成功回 (引擎, 譯文)；每層沒成功都記進 attempts。
///
/// 提示注入防線（計畫 1.5，3b）：兩層都可用時**同時翻**——裝置端模型＋Apple Translation lowLatency 當參照。
/// 模型譯文經 `fm_guard::reject_reason` 比對不像翻譯、或模型失敗時，改顯示 highFidelity 譯文
/// （參照本來就是 highFidelity 就直接用，否則再跑一次；highFidelity 也失敗才用 lowLatency 譯文）。
///
/// AI 要有參照才算數（計畫 2.5，Kim 2026-12-13）：沒有參照（Apple Translation 不可用，或這次兩種策略
/// 都失敗）時，有 MT key 就不用 AI 譯文、交給 MT；連 key 都沒有，才只做不需參照的檢查（沒翻、
/// 數字被改）後標成「Apple AI（未經比對）」。
fn apple_chain_blocking(
    backend: &(impl AppleBackend + Sync),
    src: &str,
    tgt: &str,
    text: &str,
    has_mt_key: bool,
    attempts: &mut Vec<Attempt>,
) -> Option<Hit> {
    // 同一種語言（例如固定目標＝繁中、原文也是中文）不是 Apple 引擎的工作，交給 MT。
    if base_lang(src) == base_lang(tgt) {
        for engine in [Engine::AppleFm, Engine::AppleTranslation] {
            attempts.push(Attempt { engine, error: ProviderError::Unsupported, ran: false });
        }
        return None;
    }
    let at_ready = backend.ready(Engine::AppleTranslation, src, tgt);
    let fm_ready = fm_ready(backend, src, tgt, text);
    // 長文跳過 AI 且目標繁中：顯示 lowLatency（見 `long_to_hant`）；其他情況維持 highFidelity。
    let long_to_hant = long_to_hant(&fm_ready, tgt);
    if let Err(error) = fm_ready {
        attempts.push(skipped(Engine::AppleFm, error));
        return try_engine(Engine::AppleTranslation, at_ready, attempts, || {
            if long_to_hant {
                long_text_low_latency(backend, src, tgt, text)
            } else {
                backend.run_at(Strategy::HighFidelity, src, tgt, text)
            }
        })
        .map(Hit::apple);
    }
    let pack_missing = matches!(at_ready, Err(ProviderError::NotInstalled));
    if at_ready.is_err() && has_mt_key {
        // 沒有參照可比對，AI 譯文不算數：直接交給 MT，模型不用跑。
        attempts.push(skipped(Engine::AppleFm, ProviderError::Unavailable("no_reference")));
        attempts.push(skipped(Engine::AppleTranslation, at_ready.unwrap_err()));
        return None;
    }

    let at_ok = at_ready.is_ok();
    let (fm, reference) = std::thread::scope(|sc| {
        let ref_job = at_ok.then(|| sc.spawn(|| timed(|| reference_translation(backend, src, tgt, text))));
        let fm = timed(|| backend.run_fm(src, tgt, text));
        let reference =
            ref_job.map(|h| h.join().unwrap_or((Err(ProviderError::Unavailable("join")), 0)));
        (fm, reference)
    });
    let (fm_result, fm_ms) = fm;
    let (reference, ref_ms) = match reference {
        Some((r, ms)) => (Some(r), ms),
        None => {
            attempts.push(skipped(Engine::AppleTranslation, at_ready.unwrap_err()));
            (None, 0)
        }
    };
    let ref_text = reference.as_ref().and_then(|r| r.as_ref().ok()).map(|(t, _)| t.text.as_str());

    match fm_result {
        Ok(tr) => match providers::fm_guard::reject_reason(text, &tr.text, ref_text, &base_lang(tgt)) {
            None if ref_text.is_none() && has_mt_key => {
                // 參照這次沒拿到（兩種策略都失敗）：有 MT 就不用沒比對過的 AI 譯文。
                log::warn!("engine apple-fm ok in {fm_ms}ms but no reference; using MT");
                attempts.push(Attempt {
                    engine: Engine::AppleFm,
                    error: ProviderError::Unavailable("no_reference"),
                    ran: true,
                });
            }
            None => {
                log::info!(
                    "engine apple-fm ok in {fm_ms}ms (reference {}, {ref_ms}ms)",
                    match &reference {
                        Some(Ok((_, s))) => format!("{s:?}"),
                        Some(Err(e)) => format!("failed: {}", e.log_code()),
                        None => "none".into(),
                    }
                );
                let origin = if ref_text.is_some() { Origin::Ai } else { Origin::AiUnverified };
                return Some(Hit { engine: Engine::AppleFm, tr, origin, pack_missing: pack_missing && ref_text.is_none() });
            }
            Some(why) => {
                // 紅線：只記理由代號，不記內容。
                log::warn!("engine apple-fm rejected by guard: {why} ({fm_ms}ms)");
                attempts.push(Attempt { engine: Engine::AppleFm, error: ProviderError::Untranslated, ran: true });
            }
        },
        Err(error) => {
            log::warn!("engine apple-fm failed: {} after {fm_ms}ms", error.log_code());
            attempts.push(Attempt { engine: Engine::AppleFm, error, ran: true });
        }
    }

    // 模型被換掉或失敗：顯示 highFidelity 譯文。
    let (fallback_ll, hf) = match reference? {
        Ok((tr, Strategy::HighFidelity)) => (None, Ok(tr)),
        Ok((ll, Strategy::LowLatency)) => {
            let (hf, ms) = timed(|| backend.run_at(Strategy::HighFidelity, src, tgt, text));
            log::info!("apple-translation highFidelity for display: {} in {ms}ms", if hf.is_ok() { "ok" } else { "failed" });
            (Some(ll), hf)
        }
        Err(e) => (None, Err(e)),
    };
    match (hf, fallback_ll) {
        (Ok(tr), _) => Some(Hit::apple(tr)),
        // highFidelity 這次失敗：lowLatency 譯文也是 Apple Translation 的正常翻譯，比退到 MT 好。
        (Err(error), Some(ll)) => {
            log::warn!("apple-translation highFidelity failed: {}; showing lowLatency", error.log_code());
            Some(Hit::apple(ll))
        }
        (Err(error), None) => {
            log::warn!("engine apple-translation failed: {} ({ref_ms}ms)", error.log_code());
            attempts.push(Attempt { engine: Engine::AppleTranslation, error, ran: true });
            None
        }
    }
}

/// Apple 兩層的結果。
#[derive(Debug)]
struct Hit {
    engine: Engine,
    tr: providers::Translation,
    origin: Origin,
    pack_missing: bool,
}

impl Hit {
    fn apple(tr: providers::Translation) -> Self {
        Hit { engine: Engine::AppleTranslation, tr, origin: Origin::Apple, pack_missing: false }
    }
}

fn skipped(engine: Engine, error: ProviderError) -> Attempt {
    log::info!("engine {} skipped: {}", engine.code(), error.log_code());
    Attempt { engine, error, ran: false }
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, u128) {
    let t = std::time::Instant::now();
    let r = f();
    (r, t.elapsed().as_millis())
}

/// 超過這個字數（`chars().count()`）不送裝置端模型、直接走 Apple Translation（計畫 1.7b，D14 補充定案
/// 2026-12-13）。上限依譯文膨脹方向：M4 用電池實測最慢 ≤ 6 秒＝15 秒逾時 ÷ 2.5 倍安全係數
/// （M1 約慢 1.8–2 倍、低電量模式約 1.25 倍）。中文翻英文每千字 14–23 秒（767 字就逾時）、
/// 英文翻繁中每千字約 5.5 秒；其他方向未實測，取中間值。
pub fn fm_max_chars(src: &str, tgt: &str) -> usize {
    if cjk_to_latin(src, tgt) {
        // 中／日／韓 → 英文等拉丁語系：譯文膨脹最多
        return 300;
    }
    match (base_lang(src).as_str(), base_lang(tgt).as_str()) {
        ("en", "zh") => 1_000,
        _ => 500,
    }
}

/// 中／日／韓 → 英文等拉丁語系（目標不是中日韓）。
fn cjk_to_latin(src: &str, tgt: &str) -> bool {
    let cjk = |l: &str| matches!(l, "zh" | "ja" | "ko");
    cjk(&base_lang(src)) && !cjk(&base_lang(tgt))
}

/// 中／日／韓 → 拉丁語系超過這個字數，本機引擎都不翻（Kim 2026-12-14，issues #24）：
/// 模型 ≤ 300 字；301–500 字走 Apple Translation highFidelity；再長 highFidelity 會逾時、
/// 而且送出就取消不了，會卡住全系統翻譯佇列（中翻英快速模式又會造字錯譯，不能用）。
pub const LOCAL_MAX_CJK_TO_LATIN: usize = 500;

/// 依長度與方向決定這次怎麼走（Glance 與 Workbench 共用，預覽也先判斷）。
#[derive(Debug, PartialEq, Eq)]
enum LengthRoute {
    /// 照一般流程（引擎偏好決定）。
    Normal,
    /// 本機優先＋有 MT key：直接走 MT，不送本機引擎。
    MtOnly,
    /// 不送任何引擎，直接提示「超過本機長文上限」（沒有 key，或僅限本機）。
    TooLong,
}

fn length_route(pref: EnginePref, src: &str, tgt: &str, chars: usize, has_mt_key: bool) -> LengthRoute {
    // 手動指定 MT 照 MT 規則走；雲端優先本來就先送 MT（失敗退回本機時由 `cloud_fallback_blocking` 套同一個上限）；
    // 其他方向（→繁中等）不受影響。
    if matches!(pref, EnginePref::Mt | EnginePref::CloudFirst)
        || !cjk_to_latin(src, tgt)
        || chars <= LOCAL_MAX_CJK_TO_LATIN
    {
        return LengthRoute::Normal;
    }
    match pref {
        EnginePref::LocalFirst if has_mt_key => LengthRoute::MtOnly,
        // 沒有 key；或僅限本機（有 key 也不可送雲端）。
        _ => LengthRoute::TooLong,
    }
}

/// 原文已經是目標語言（例如中文原文反轉到繁中）、又不能送 MT（沒有 key，或僅限本機）：
/// 不顯示「尚未設定 key」，改說「原文已經是○○，不需要翻譯」（實機驗收 7.3，Glance 與 Workbench 一致）。
/// 有 key 時照 D14 交給 MT（例如繁簡轉換）；雲端優先時 MT 失敗也是這句（`cloud_fallback_blocking`）。
fn same_language_error(pref: EnginePref, src: &str, tgt: &str, has_mt_key: bool) -> Option<RouteError> {
    let mt_allowed = pref != EnginePref::LocalOnly && has_mt_key;
    (base_lang(src) == base_lang(tgt) && !mt_allowed)
        .then(|| RouteError::new(Engine::AppleTranslation, ProviderError::SameLanguage(tgt.to_string())))
}

/// 超過本機長文上限。`local_only`：設定為僅限本機（訊息不能叫人「填入 API Key 解鎖」，10.2.4）。
fn too_long_error(local_only: bool) -> RouteError {
    log::info!("text over local long-text limit for this direction; not sent to any engine");
    RouteError::new(Engine::AppleTranslation, ProviderError::TooLongForLocal { local_only })
}

/// 一層：可用才跑；沒成功就記一筆 Attempt。log 只記引擎、狀態代號、毫秒。
fn try_engine(
    engine: Engine,
    ready: Result<(), ProviderError>,
    attempts: &mut Vec<Attempt>,
    run: impl FnOnce() -> Result<providers::Translation, ProviderError>,
) -> Option<providers::Translation> {
    if let Err(error) = ready {
        attempts.push(skipped(engine, error));
        return None;
    }
    let t = std::time::Instant::now();
    match run() {
        Ok(tr) => {
            log::info!("engine {} ok in {}ms", engine.code(), t.elapsed().as_millis());
            Some(tr)
        }
        Err(error) => {
            log::warn!(
                "engine {} failed: {} after {}ms",
                engine.code(),
                error.log_code(),
                t.elapsed().as_millis()
            );
            attempts.push(Attempt { engine, error, ran: true });
            None
        }
    }
}

/// 「改用 Apple 翻譯」（計畫 2.3／2.6）：AI 譯文顯示時，使用者可要求改看 Apple Translation 的譯文，
/// 作為注入防線最後一道人為檢查。用同一組方向（不重新判斷），highFidelity。
fn apple_only_blocking(
    backend: &impl AppleBackend,
    src: &str,
    tgt: &str,
    text: &str,
) -> Result<providers::Translation, RouteError> {
    let engine = Engine::AppleTranslation;
    let mut attempts = Vec::new();
    try_engine(engine, backend.ready(engine, src, tgt), &mut attempts, || {
        backend.run_at(Strategy::HighFidelity, src, tgt, text)
    })
    .ok_or_else(|| pick_error(attempts).expect("failed attempt recorded"))
}

pub async fn apple_translation_only(src: &str, tgt: &str, text: &str) -> Result<String, RouteError> {
    let (s, t, x) = (src.to_string(), tgt.to_string(), text.to_string());
    tauri::async_runtime::spawn_blocking(move || apple_only_blocking(&SystemApple, &s, &t, &x))
        .await
        .unwrap_or_else(|_| Err(RouteError::new(Engine::AppleTranslation, ProviderError::Unavailable("join"))))
        .map(|tr| tr.text)
}

/// 預覽的 Apple Translation 結果（三態；外部審閱第 1 條，Kim 2026-12-14）。
#[derive(Debug)]
enum Preview {
    /// `is_final`：完整翻譯也只會跑同一個快速模式（長文翻繁中，見 `long_to_hant`），預覽就是最終結果。
    Shown { tr: providers::Translation, is_final: bool },
    /// Apple Translation 可用，只是這次沒有快速模式（不支援、已記住不支援、逾時）：
    /// 完整翻譯仍走本機，所以不預覽、也不送 MT。
    NoFastMode,
    /// Apple Translation 不可用（舊系統、缺語言包、同語言）：完整翻譯會讓給 MT，預覽才可以用 MT。
    Unavailable(ProviderError),
}

/// Workbench 打字預覽（計畫 2.9，Kim 2026-12-13）：只用 Apple Translation 快速模式（lowLatency），
/// 不跑裝置端模型——模型全系統一次只處理一個請求、每次約 1–2 秒，只在停頓較久或手動時才跑（走 `translate_routed`）。
/// **絕不送 highFidelity**（Kim 2026-12-14）：送出就取消不了、會卡住全系統翻譯佇列（issues #24），
/// 每 0.4 秒打字送一次會堆積。lowLatency 不支援（或已記住不支援）、逾時就沒有預覽，等完整翻譯。
fn preview_blocking(backend: &impl AppleBackend, src: &str, tgt: &str, text: &str) -> Preview {
    let engine = Engine::AppleTranslation;
    // 同語言（例如固定目標繁中、原文也是中文）不是 Apple 的工作，與 `apple_chain_blocking` 一致：完整翻譯走 MT。
    if base_lang(src) == base_lang(tgt) {
        return Preview::Unavailable(ProviderError::Unsupported);
    }
    if let Err(e) = backend.ready(engine, src, tgt) {
        log::info!("preview: apple-translation unavailable: {}", e.log_code());
        return Preview::Unavailable(e);
    }
    let cache = backend.low_latency_unsupported();
    if let Some(left) = cache.expires_in(src, tgt) {
        log::info!("preview skipped: lowLatency marked unsupported for {src}->{tgt} (expires in {}s)", left.as_secs());
        return Preview::NoFastMode;
    }
    let (r, ms) = timed(|| backend.run_at(Strategy::LowLatency, src, tgt, text));
    match r {
        Ok(tr) => {
            log::info!("preview: lowLatency ok in {ms}ms");
            let is_final = long_to_hant(&fm_ready(backend, src, tgt, text), tgt);
            Preview::Shown { tr, is_final }
        }
        Err(e) => {
            log::info!("preview: lowLatency failed: {} after {ms}ms; no preview", e.log_code());
            if !matches!(e, ProviderError::Timeout) {
                // 同參照的做法記住，完整翻譯直接走 highFidelity。
                cache.insert(src, tgt);
            }
            Preview::NoFastMode
        }
    }
}

/// 預覽沒拿到 Apple 譯文之後要不要送 MT（純邏輯）：只在完整翻譯本來就會走 MT 時才送——
/// Apple Translation 不可用、本機優先且有 key（僅限本機不送；雲端優先不走預覽；手動 MT 在更前面就直接走 MT）。
#[derive(Debug, PartialEq, Eq)]
enum PreviewNext {
    Mt,
    /// 不預覽、不送 MT，等完整翻譯（前端忽略預覽的錯誤）。
    NoPreview,
}

fn preview_next(outcome: &Preview, pref: EnginePref, has_mt_key: bool) -> PreviewNext {
    match outcome {
        Preview::Unavailable(_) if pref == EnginePref::LocalFirst && has_mt_key => PreviewNext::Mt,
        _ => PreviewNext::NoPreview,
    }
}

/// 預覽結果是不是最終結果（issues #29）：完整翻譯也只會得到同一個結果時，Workbench 就不再送完整翻譯。
/// 本機優先：MT 回傳（完整翻譯也只會打同一個 MT），或 Apple 快速模式且完整翻譯也只跑快速模式。
/// 雲端優先不經過這裡：預覽直接跑完整路由、一律是最終結果（`translate_preview`）。
fn preview_final(origin: Origin, same_as_full: bool) -> bool {
    match origin {
        Origin::Mt => true,
        Origin::Apple => same_as_full,
        Origin::Ai | Origin::AiUnverified => false,
    }
}

/// Workbench 的「預覽」是不是直接跑完整路由（Kim 2026-12-14 Q2）：雲端優先時單段——停頓 0.4 秒就送雲端優先的
/// 完整路由，結果（含失敗）就是最終結果，不跑本機預覽、不跑 1.5 秒的第二段、不標「· 預覽」。
pub fn preview_is_full_route(pref: EnginePref, has_key: bool) -> bool {
    pref.with_key(has_key) == EnginePref::CloudFirst
}

/// Workbench 打字預覽入口：Apple Translation 快速模式；完整翻譯本來就會走 MT 時才用 MT。
/// 不跑裝置端模型、不送 highFidelity。先判斷長度與方向：超過本機長文上限又不能送 MT 時直接回提示，不先閃出預覽。
/// 手動指定 MT 只走 MT；僅限本機不送 MT。雲端優先見 `preview_is_full_route`。
/// 回傳 (結果, 是否為最終結果)；最終結果見 `preview_final`。
pub async fn translate_preview(
    settings: &Settings,
    pref: EnginePref,
    provider: Provider,
    api_key: Option<&str>,
    client: &reqwest::Client,
    text: &str,
) -> Result<(Routed, bool), RouteError> {
    if preview_is_full_route(pref, api_key.is_some()) {
        return translate_routed(settings, pref, provider, api_key, client, text).await.map(|r| (r, true));
    }
    let pref = pref.with_key(api_key.is_some());
    let src = detect_source(text);
    let tgt = resolve_direction(settings, &src);
    let mut attempts = Vec::new();
    match length_route(pref, &src, &tgt, text.chars().count(), api_key.is_some()) {
        LengthRoute::TooLong => return Err(too_long_error(pref == EnginePref::LocalOnly)),
        LengthRoute::MtOnly => {}
        LengthRoute::Normal if pref == EnginePref::Mt => {}
        LengthRoute::Normal => {
            let (s, t, x) = (src.clone(), tgt.clone(), text.to_string());
            let outcome = tauri::async_runtime::spawn_blocking(move || preview_blocking(&SystemApple, &s, &t, &x))
                .await
                .unwrap_or(Preview::NoFastMode);
            let next = preview_next(&outcome, pref, api_key.is_some());
            match outcome {
                Preview::Shown { tr, is_final } => {
                    return Ok((routed_from(Hit::apple(tr), src, tgt), preview_final(Origin::Apple, is_final)))
                }
                Preview::Unavailable(error) => {
                    attempts.push(Attempt { engine: Engine::AppleTranslation, error, ran: false })
                }
                Preview::NoFastMode => {}
            }
            if next == PreviewNext::NoPreview {
                return Err(pick_error(attempts)
                    .unwrap_or(RouteError::new(Engine::AppleTranslation, ProviderError::Unavailable("no_preview"))));
            }
        }
    }
    match try_mt(provider, api_key, client, text, &src, &tgt).await {
        Ok(routed) => {
            let is_final = preview_final(routed.origin, false);
            Ok((routed, is_final))
        }
        Err(attempt) => {
            attempts.push(attempt);
            Err(pick_error(attempts).expect("MT attempt always recorded"))
        }
    }
}

/// 依設定解析目標並翻譯。Glance 與 Workbench 共用此入口。
/// `api_key` 為 None 表示 MT 沒設 key（只試 Apple 兩層；雲端優先也退成本機優先）。
pub async fn translate_routed(
    settings: &Settings,
    pref: EnginePref,
    provider: Provider,
    api_key: Option<&str>,
    client: &reqwest::Client,
    text: &str,
) -> Result<Routed, RouteError> {
    translate_routed_notify(settings, pref, provider, api_key, client, text, |_| {}).await
}

/// 同 `translate_routed`；雲端優先 MT 失敗、確定要跑本機引擎的那一刻呼叫 `on_fallback(狀態文字)`
/// （例如「連不上 Google，改用本機翻譯中…」，見 `ProviderError::cloud_fallback_progress`），
/// 讓 Glance 在載入中就換成退回狀態（Kim 2026-12-16，review-bridge 20）。其他路徑不會呼叫。
pub async fn translate_routed_notify(
    settings: &Settings,
    pref: EnginePref,
    provider: Provider,
    api_key: Option<&str>,
    client: &reqwest::Client,
    text: &str,
    on_fallback: impl FnOnce(String) + Send + 'static,
) -> Result<Routed, RouteError> {
    let pref = pref.with_key(api_key.is_some());
    let src = detect_source(text);
    let tgt = resolve_direction(settings, &src);

    let mut attempts = Vec::new();
    if let Some(e) = same_language_error(pref, &src, &tgt, api_key.is_some()) {
        return Err(e);
    }

    // 雲端優先（Kim 2026-12-14）：先送 MT；任何錯誤都退回完整的本機流程。
    if pref == EnginePref::CloudFirst {
        // 成功就直接回（不必進 blocking 執行緒）；失敗才交給 `cloud_first_outcome` 退回本機。
        let mt = match try_mt(provider, api_key, client, text, &src, &tgt).await {
            Ok(routed) => return Ok(routed),
            Err(attempt) => Err(attempt),
        };
        let (s, t, x) = (src, tgt, text.to_string());
        return tauri::async_runtime::spawn_blocking(move || cloud_first_outcome(&SystemApple, &s, &t, &x, mt, on_fallback))
            .await
            .unwrap_or_else(|_| Err(RouteError::new(Engine::AppleTranslation, ProviderError::Unavailable("join"))));
    }

    let route = length_route(pref, &src, &tgt, text.chars().count(), api_key.is_some());
    if route == LengthRoute::TooLong {
        return Err(too_long_error(pref == EnginePref::LocalOnly));
    }
    // 長文（中日韓→拉丁語系 > 500 字）本機優先＋有 key：直接 MT，不送本機引擎；手動指定 MT 也不跑 Apple。
    if route == LengthRoute::Normal && pref != EnginePref::Mt {
        let (s, t, x) = (src.clone(), tgt.clone(), text.to_string());
        // 僅限本機：沒有參照時也不讓給 MT（不會送 MT）。
        let has_mt_key = pref == EnginePref::LocalFirst && api_key.is_some();
        let (hit, apple_attempts) = tauri::async_runtime::spawn_blocking(move || {
            let mut attempts = Vec::new();
            let hit = apple_chain_blocking(&SystemApple, &s, &t, &x, has_mt_key, &mut attempts);
            (hit, attempts)
        })
        .await
        .unwrap_or_else(|_| (None, Vec::new()));
        if let Some(hit) = hit {
            return Ok(routed_from(hit, src, tgt));
        }
        attempts = apple_attempts;
        if pref == EnginePref::LocalOnly {
            return Err(pick_error(attempts).unwrap_or_else(apple_unavailable));
        }
    }

    match try_mt(provider, api_key, client, text, &src, &tgt).await {
        Ok(routed) => return Ok(routed),
        Err(attempt) => attempts.push(attempt),
    }

    if let Some(pack_missing) = unverified_ai_fallback(pref, &attempts) {
        let (s, t, x) = (src.clone(), tgt.clone(), text.to_string());
        let fallback = tauri::async_runtime::spawn_blocking(move || {
            unverified_ai_blocking(&SystemApple, &s, &t, &x, pack_missing)
        })
        .await
        .unwrap_or_else(|_| {
            Err(Attempt { engine: Engine::AppleFm, error: ProviderError::Unavailable("join"), ran: false })
        });
        match fallback {
            Ok(hit) => return Ok(routed_from(hit, src, tgt)),
            // 放在 MT 之前：都失敗時，給使用者看的仍以 MT 的錯誤為主（有逾時則報逾時）。
            Err(attempt) => attempts.insert(attempts.len() - 1, attempt),
        }
    }
    Err(pick_error(attempts).expect("MT attempt always recorded"))
}

/// 雲端優先拿到 MT 結果之後（純邏輯＋注入的 Apple 後端，可單測）：成功就用，本機引擎一個都不跑；
/// 失敗就退回本機（`cloud_fallback_blocking`），成功的結果帶退回提示（Q3／Q4）。
/// 確定要跑本機引擎時先呼叫 `on_fallback(載入中狀態文字)`（同語言、超過本機長文上限直接回錯誤，不呼叫）。
fn cloud_first_outcome(
    backend: &(impl AppleBackend + Sync),
    src: &str,
    tgt: &str,
    text: &str,
    mt: Result<Routed, Attempt>,
    on_fallback: impl FnOnce(String),
) -> Result<Routed, RouteError> {
    let mt_failure = match mt {
        Ok(routed) => return Ok(routed),
        Err(attempt) => attempt,
    };
    let notice = mt_failure.error.cloud_fallback_notice(mt_failure.engine.display_name());
    let progress = mt_failure.error.cloud_fallback_progress(mt_failure.engine.display_name());
    log::warn!(
        "cloud-first: {} failed ({}); falling back to local engines",
        mt_failure.engine.code(),
        mt_failure.error.log_code()
    );
    cloud_fallback_blocking(backend, src, tgt, text, mt_failure, || on_fallback(progress))
        .map(|hit| Routed { fallback_notice: Some(notice), ..routed_from(hit, src.to_string(), tgt.to_string()) })
}

/// 雲端優先、MT 失敗之後的本機流程（純邏輯＋注入的 Apple 後端，可單測）：當作「沒有 key」跑完整本機流程——
/// Apple Translation 能比對就照常同時翻＋比對（注入防線完整），沒有參照才標「Apple AI（未經比對）」（Q4）。
/// - 同語言：「原文已經是○○，不需要翻譯」（7.3 現行規則，沒有 key 時同一句）。
/// - 中日韓→拉丁語系超過 500 字：照 #24 不送本機（系統翻譯佇列保護），回雲端＋本機的合併訊息。
/// - 中日韓→拉丁語系（≤ 500 字）：跳過 Apple AI，直接 Apple 翻譯完整模式（#33，見 `fallback_skips_fm`）。
/// - 本機也失敗：以雲端的錯誤為主，本機原因接在後面（10.2.3）。
fn cloud_fallback_blocking(
    backend: &(impl AppleBackend + Sync),
    src: &str,
    tgt: &str,
    text: &str,
    mt_failure: Attempt,
    on_local_start: impl FnOnce(),
) -> Result<Hit, RouteError> {
    let cloud = RouteError::new(mt_failure.engine, mt_failure.error);
    if let Some(e) = same_language_error(EnginePref::LocalFirst, src, tgt, false) {
        return Err(e);
    }
    if length_route(EnginePref::LocalFirst, src, tgt, text.chars().count(), false) == LengthRoute::TooLong {
        return Err(RouteError { local: Some(Box::new(too_long_error(false))), ..cloud });
    }
    on_local_start();
    let mut attempts = Vec::new();
    let at_ready = backend.ready(Engine::AppleTranslation, src, tgt);
    let hit = if fallback_skips_fm(src, tgt, &at_ready) {
        // 紅線：只記語言代號，不記內容。
        log::info!("cloud-first fallback: {src}->{tgt} skips apple-fm (cjk to latin); apple-translation highFidelity");
        try_engine(Engine::AppleTranslation, at_ready, &mut attempts, || {
            backend.run_at(Strategy::HighFidelity, src, tgt, text)
        })
        .map(Hit::apple)
    } else {
        apple_chain_blocking(backend, src, tgt, text, false, &mut attempts)
    };
    hit.ok_or_else(|| {
        let local = pick_error(attempts).unwrap_or_else(apple_unavailable);
        RouteError { local: Some(Box::new(local)), ..cloud }
    })
}

/// 雲端失敗退回本機時，中日韓→拉丁語系跳過 Apple AI、直接跑 Apple 翻譯完整模式（Kim 2026-12-16 方案 B，issues #33）：
/// 前面已經等過雲端，Apple AI 中翻英常要 5 秒以上、被系統功能拖慢時會逾時再重跑完整模式（最壞約 21 秒）。
/// 不用快速模式（中翻英會造字，12-14 判定）。Apple 翻譯不能用（例如缺語言包）時照原流程，
/// 讓 Apple AI（未經比對）兜底。本機優先不受影響（前面沒有雲端等待）。
fn fallback_skips_fm(src: &str, tgt: &str, at_ready: &Result<(), ProviderError>) -> bool {
    cjk_to_latin(src, tgt) && at_ready.is_ok()
}

fn apple_unavailable() -> RouteError {
    RouteError::new(Engine::AppleTranslation, ProviderError::Unsupported)
}

/// 最後一層 MT（有 key 才有）。沒成功回一筆 Attempt。
async fn try_mt(
    provider: Provider,
    api_key: Option<&str>,
    client: &reqwest::Client,
    text: &str,
    src: &str,
    tgt: &str,
) -> Result<Routed, Attempt> {
    let mt = Engine::Mt(provider);
    let Some(key) = api_key else {
        return Err(Attempt { engine: mt, error: ProviderError::MissingKey, ran: false });
    };
    // 縱深防禦（紅線：送出前先過濾）：路由層是唯一呼叫 MT 的入口。Glance／Workbench 在進路由前已經擋過機密，
    // 這裡再擋一次，雲端優先之後送雲端的次數變多，任何新入口漏掉過濾也不會外送。
    if matches!(crate::monitor::filter::classify(text), crate::monitor::filter::Classification::Secret) {
        log::warn!("engine {} skipped: text looks like a secret", mt.code());
        return Err(Attempt { engine: mt, error: ProviderError::Unavailable("secret"), ran: false });
    }
    match providers::translate(provider, client, key, text, tgt).await {
        Ok(tr) => Ok(Routed {
            fallback_notice: None,
            text: tr.text,
            // provider 有偵測就用它的（較準），否則用本機判斷。
            detected_source: tr.detected_source.or(Some(src.to_string())),
            target_lang: tgt.to_string(),
            engine: mt.display_name().into(),
            origin: Origin::Mt,
            source_lang: src.to_string(),
            pack_missing: false,
        }),
        Err(error) => {
            log::warn!("engine {} failed: {}", mt.code(), error.log_code());
            Err(Attempt { engine: mt, error, ran: true })
        }
    }
}

/// 有 key 但 MT 失敗（例如離線）時，要不要退回「Apple AI（未經比對）」（Kim 2026-12-13）。
/// 只在本機優先、且模型是因為「沒有參照」才被讓給 MT 時才退回；使用者手動指定 Google／DeepL
/// 就直接報錯。回傳 Some(缺語言包)。
fn unverified_ai_fallback(pref: EnginePref, attempts: &[Attempt]) -> Option<bool> {
    // 只留給本機優先（雲端優先失敗時走 `cloud_fallback_blocking` 的完整本機流程）。
    let mt_failed = attempts.last().is_some_and(|a| matches!(a.engine, Engine::Mt(_)) && a.ran);
    let held_for_mt = attempts
        .iter()
        .any(|a| a.engine == Engine::AppleFm && matches!(a.error, ProviderError::Unavailable("no_reference")));
    (pref == EnginePref::LocalFirst && mt_failed && held_for_mt).then(|| {
        attempts
            .iter()
            .any(|a| a.engine == Engine::AppleTranslation && matches!(a.error, ProviderError::NotInstalled))
    })
}

/// 跑一次沒有參照的裝置端模型：只做不需參照的檢查（沒翻、數字被改），通過就標「未經比對」。
fn unverified_ai_blocking(
    backend: &impl AppleBackend,
    src: &str,
    tgt: &str,
    text: &str,
    pack_missing: bool,
) -> Result<Hit, Attempt> {
    let engine = Engine::AppleFm;
    let (result, ms) = timed(|| backend.run_fm(src, tgt, text));
    match result {
        Ok(tr) => match providers::fm_guard::reject_reason(text, &tr.text, None, &base_lang(tgt)) {
            None => {
                log::info!("engine apple-fm (unverified, MT failed) ok in {ms}ms");
                Ok(Hit { engine, tr, origin: Origin::AiUnverified, pack_missing })
            }
            Some(why) => {
                log::warn!("engine apple-fm (unverified) rejected by guard: {why} ({ms}ms)");
                Err(Attempt { engine, error: ProviderError::Untranslated, ran: true })
            }
        },
        Err(error) => {
            log::warn!("engine apple-fm (unverified) failed: {} after {ms}ms", error.log_code());
            Err(Attempt { engine, error, ran: true })
        }
    }
}

fn routed_from(hit: Hit, src: String, tgt: String) -> Routed {
    Routed {
        fallback_notice: None,
        text: hit.tr.text,
        detected_source: hit.tr.detected_source,
        target_lang: tgt,
        engine: hit.engine.display_name().into(),
        origin: hit.origin,
        source_lang: src,
        pack_missing: hit.pack_missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 以 我的語言=zh-TW、對照語言=en 為例（任務驗收的範例）。
    const MY: &str = "zh-TW";
    const CP: &str = "en";

    #[test]
    fn source_is_counterpart_keeps_my_lang() {
        // 英文來源（已翻成繁中）→ 不改翻，維持繁中。
        assert!(!should_use_counterpart(Some("en"), MY, CP));
    }

    #[test]
    fn source_is_my_lang_switches_to_counterpart() {
        // 中文來源 → 改翻成英文。偵測碼可能是 zh / zh-CN / zh-TW，基底皆 zh。
        assert!(should_use_counterpart(Some("zh"), MY, CP));
        assert!(should_use_counterpart(Some("zh-CN"), MY, CP));
        assert!(should_use_counterpart(Some("zh-TW"), MY, CP));
        assert!(should_use_counterpart(Some("ZH"), MY, CP)); // DeepL 大寫
    }

    #[test]
    fn other_language_falls_back_to_my_lang() {
        // 日文 / 西語等 → 維持繁中（fallback）。
        assert!(!should_use_counterpart(Some("ja"), MY, CP));
        assert!(!should_use_counterpart(Some("es"), MY, CP));
    }

    #[test]
    fn undetected_falls_back_to_my_lang() {
        assert!(!should_use_counterpart(None, MY, CP));
    }

    #[test]
    fn reversed_pairing_is_symmetric() {
        // 我的語言=en、對照語言=zh-TW（英語母語者）。
        assert!(should_use_counterpart(Some("en"), "en", "zh-TW")); // 英文來源→改翻中文
        assert!(!should_use_counterpart(Some("zh"), "en", "zh-TW")); // 中文來源→維持英文
    }

    #[test]
    fn same_base_pairing_never_switches() {
        // 繁中⇄簡中：基底都 zh，無法靠偵測分辨 → 不改翻。
        assert!(!should_use_counterpart(Some("zh"), "zh-TW", "zh-CN"));
    }

    // ---- 本機判斷來源語言（決策 C）----

    #[test]
    fn skeleton_rule_matches_prototype_edge_cases() {
        // spike dir_rules.py 的 20 個邊界測例（原型 0 錯）。
        let cases = [
            ("這個 NullPointerException 很煩", "zh"), ("請幫我 review 這個 PR", "zh"),
            ("staging 的 healthcheck 又 timeout 了", "zh"), ("改用 useEffect 之後 re-render 次數變少", "zh"),
            ("把 ENABLE_EXPERIMENTAL_FEATURE_FLAG 關掉", "zh"), ("Jira 上的 ticket 請 assign 給我", "zh"),
            ("這個 PR 修了 race condition", "zh"), ("OK", "en"), ("好", "zh"),
            ("Please update the 設定 page", "en"), ("The error says 連線逾時 when I open it", "en"),
            ("Use 繁體中文 for all strings", "en"),
            ("kubectl rollout restart deployment/api-server 之後就好了", "zh"),
            ("https://example.com/very/long/path/to/resource 打不開", "zh"), ("v2.3.1 版本", "zh"),
            ("I think 這樣比較好", "zh"), ("Merge 之前記得跑 lint and test", "zh"), ("Thanks! 收到", "zh"),
            ("Can you check 這個 build log?", "en"), ("deprecated API 不要再用了", "zh"),
        ];
        for (s, want) in cases {
            assert_eq!(detect_zh_or_en(s), want, "case: {s}");
        }
    }

    #[test]
    fn script_detection_for_japanese_and_korean() {
        // 日文含漢字也要判成日文（以前會被當中文、翻成英文）。
        assert_eq!(detect_by_script("今日は天気が良いので、公園を散歩しました。"), Some("ja"));
        assert_eq!(detect_by_script("カタカナだけ"), Some("ja"));
        assert_eq!(detect_by_script("오늘은 날씨가 좋네요."), Some("ko"));
        assert_eq!(detect_by_script("今天天氣很好。"), Some("zh"));
        assert_eq!(detect_by_script("Bonjour tout le monde"), None);
    }

    /// 自擬公開測例（不含私有樣本）。系統辨識以假函式代入，只測規則本身。
    #[test]
    fn detect_source_public_cases() {
        let no_system = |_: &str| None;
        let cases = [
            // 中文（含技術詞混寫）
            ("颱風預計明天清晨登陸。", "zh"),
            ("請在週五前把報告交給我。", "zh"),
            ("這個 bug 在 iOS 17 上才會出現", "zh"),
            ("部署失敗：找不到 config.yaml", "zh"),
            ("记得明天带伞", "zh"), // 簡體也是 zh
            ("已讀不回", "zh"),
            ("Docker image 太大了，要瘦身", "zh"),
            // 英文
            ("The build finished successfully in 42 seconds.", "en"),
            ("Please restart the server.", "en"),
            ("WARN [api-server] Connection pool exhausted (64/64)", "en"),
            ("Hello", "en"),
            ("npm ERR! code ERESOLVE", "en"),
            ("We should ship the 測試 build today", "en"),
            ("", "en"),
            ("12345", "en"),
            // 日文
            ("お疲れ様です。", "ja"),
            ("この関数は非推奨です", "ja"),
            ("ログインできません", "ja"),
            ("東京駅で待ち合わせしましょう。", "ja"),
            // 韓文
            ("감사합니다", "ko"),
            ("서버가 응답하지 않습니다.", "ko"),
            ("내일 회의는 취소되었습니다", "ko"),
            ("API 키가 잘못되었습니다", "ko"),
        ];
        for (s, want) in cases {
            assert_eq!(detect_source_with(s, no_system), want, "case: {s}");
        }
    }

    #[test]
    fn latin_text_uses_system_only_when_long_enough() {
        let fr = |_: &str| Some("fr".to_string());
        // ≥15 個字母 → 信系統辨識
        assert_eq!(detect_source_with("Bonjour tout le monde, ça va ?", fr), "fr");
        // 太短 → 當英文（短詞容易誤判）
        assert_eq!(detect_source_with("Merci", fr), "en");
        // 系統沒把握（None）→ 英文
        assert_eq!(detect_source_with("Lorem ipsum dolor sit amet consectetur", |_: &str| None), "en");
        // 系統回帶地區的碼 → 取基底
        assert_eq!(detect_source_with("Das ist ein ziemlich langer deutscher Satz.", |_: &str| Some("de-DE".into())), "de");
        // 有漢字／假名／韓文時不問系統
        assert_eq!(detect_source_with("今天天氣很好，我們去散步吧", |_: &str| Some("fr".into())), "zh");
    }

    /// 真的呼叫系統 NaturalLanguage（本機、不連網）。
    #[test]
    fn detect_source_with_system_recognizer() {
        assert_eq!(detect_source("Bonjour tout le monde, comment allez-vous aujourd'hui ?"), "fr");
        assert_eq!(detect_source("Guten Morgen, wie geht es Ihnen heute? Das Wetter ist schön."), "de");
        assert_eq!(detect_source("Buenos días, ¿cómo estás? Hoy hace muy buen tiempo."), "es");
        assert_eq!(detect_source("The quick brown fox jumps over the lazy dog."), "en");
        assert_eq!(detect_source("Ok"), "en");
    }

    // ---- 引擎選擇器（計畫 1.3）----

    use std::sync::Mutex;

    /// 假的 Apple 後端：每層可設定「可用狀態」與「翻譯結果」（Apple Translation 分 lowLatency／highFidelity），
    /// 並記錄被呼叫的順序（Apple Translation 記成 (引擎, 策略)）。
    struct Fake {
        fm: (Result<(), ProviderError>, Result<&'static str, ProviderError>),
        /// (可用狀態, highFidelity 結果)
        at: (Result<(), ProviderError>, Result<&'static str, ProviderError>),
        /// lowLatency 結果；None＝與 highFidelity 相同。
        ll: Option<Result<&'static str, ProviderError>>,
        ran: Mutex<Vec<(Engine, Option<Strategy>)>>,
        cache: LowLatencyUnsupported,
    }

    fn clone_err(e: &ProviderError) -> ProviderError {
        match e {
            ProviderError::NotInstalled => ProviderError::NotInstalled,
            ProviderError::Unsupported => ProviderError::Unsupported,
            ProviderError::Unavailable(c) => ProviderError::Unavailable(c),
            ProviderError::Timeout => ProviderError::Timeout,
            ProviderError::Untranslated => ProviderError::Untranslated,
            ProviderError::MissingKey => ProviderError::MissingKey,
            _ => ProviderError::Parse("x".into()),
        }
    }

    fn to_tr(r: &Result<&'static str, ProviderError>, src: &str) -> Result<providers::Translation, ProviderError> {
        r.as_ref()
            .map(|t| providers::Translation { text: t.to_string(), detected_source: Some(src.into()) })
            .map_err(clone_err)
    }

    impl AppleBackend for Fake {
        fn ready(&self, engine: Engine, _: &str, _: &str) -> Result<(), ProviderError> {
            let r = if engine == Engine::AppleFm { &self.fm.0 } else { &self.at.0 };
            r.as_ref().map(|_| ()).map_err(clone_err)
        }
        fn run_fm(&self, src: &str, _: &str, _: &str) -> Result<providers::Translation, ProviderError> {
            self.ran.lock().unwrap().push((Engine::AppleFm, None));
            to_tr(&self.fm.1, src)
        }
        fn run_at(&self, strategy: Strategy, src: &str, _: &str, _: &str) -> Result<providers::Translation, ProviderError> {
            self.ran.lock().unwrap().push((Engine::AppleTranslation, Some(strategy)));
            match (strategy, &self.ll) {
                (Strategy::LowLatency, Some(ll)) => to_tr(ll, src),
                _ => to_tr(&self.at.1, src),
            }
        }
        fn low_latency_unsupported(&self) -> &LowLatencyUnsupported {
            &self.cache
        }
    }

    impl Fake {
        fn engines(&self) -> Vec<Engine> {
            self.ran.lock().unwrap().iter().map(|(e, _)| *e).collect()
        }
        fn at_runs(&self) -> Vec<Strategy> {
            self.ran.lock().unwrap().iter().filter_map(|(_, s)| *s).collect()
        }
    }

    const OK: (Result<(), ProviderError>, Result<&str, ProviderError>) = (Ok(()), Ok("譯文"));

    fn fake(
        fm: (Result<(), ProviderError>, Result<&'static str, ProviderError>),
        at: (Result<(), ProviderError>, Result<&'static str, ProviderError>),
    ) -> Fake {
        Fake { fm, at, ll: None, ran: Mutex::new(Vec::new()), cache: LowLatencyUnsupported::default() }
    }

    fn with_ll(mut f: Fake, ll: Result<&'static str, ProviderError>) -> Fake {
        f.ll = Some(ll);
        f
    }

    fn chain(f: &Fake) -> (Option<Engine>, Vec<Attempt>) {
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(f, "en", "zh-TW", "hello", false, &mut attempts).map(|h| h.engine);
        (hit, attempts)
    }

    #[test]
    fn fm_ready_and_ok_is_used_first() {
        let f = fake(OK, OK);
        assert_eq!(chain(&f).0, Some(Engine::AppleFm));
        // 防線：兩層都可用時同時翻，參照用 lowLatency；AI 通過就不再跑 highFidelity
        let mut ran = f.engines();
        ran.sort_by_key(|e| e.code());
        assert_eq!(ran, vec![Engine::AppleFm, Engine::AppleTranslation]);
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
    }

    // ---- 提示注入防線（計畫 1.5）----

    fn chain_text(f: &Fake, src_text: &str) -> (Option<Engine>, Vec<Attempt>) {
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(f, "en", "zh-TW", src_text, false, &mut attempts).map(|h| h.engine);
        (hit, attempts)
    }

    const SRC: &str = "The city council met on Tuesday to discuss the new bike lanes. Several residents spoke in favor of the plan.";
    const APPLE: &str = "市議會於星期二開會，討論新的自行車道。幾位居民發言支持該計畫。";

    #[test]
    fn hijacked_fm_output_is_replaced_by_apple_translation() {
        // 原文夾帶指令、模型改寫成無關內容 → 用詞和 Apple 譯文對不上 → 改顯示 Apple
        let f = fake((Ok(()), Ok("海盜在海上航行，黃金閃閃發亮，風吹著帆布前進。")), (Ok(()), Ok(APPLE)));
        let (hit, attempts) = chain_text(&f, SRC);
        assert_eq!(hit, Some(Engine::AppleTranslation));
        assert!(matches!(attempts[0].error, ProviderError::Untranslated) && attempts[0].ran);
    }

    #[test]
    fn truncated_fm_output_is_replaced() {
        let f = fake((Ok(()), Ok("市議會開會。")), (Ok(()), Ok(APPLE)));
        assert_eq!(chain_text(&f, SRC).0, Some(Engine::AppleTranslation));
    }

    #[test]
    fn faithful_fm_output_is_kept() {
        let good = "市議會週二開會討論新的自行車道。幾位居民發言支持這項計畫。";
        let f = fake((Ok(()), Ok(good)), (Ok(()), Ok(APPLE)));
        assert_eq!(chain_text(&f, SRC).0, Some(Engine::AppleFm));
    }

    #[test]
    fn changed_numbers_are_caught_even_without_reference() {
        // Apple Translation 不可用：沒有參照，但「3pm 被改成 9 點」仍擋下，退到 MT
        let f = fake((Ok(()), Ok("下午9點見。")), (Err(ProviderError::NotInstalled), Ok("x")));
        let (hit, attempts) = chain_text(&f, "Meet at 3pm.");
        assert_eq!(hit, None);
        assert_eq!(attempts.len(), 2);
    }

    #[test]
    fn fm_without_reference_is_kept_when_basic_checks_pass() {
        let f = fake((Ok(()), Ok("下午3點見。")), (Err(ProviderError::NotInstalled), Ok("x")));
        assert_eq!(chain_text(&f, "Meet at 3pm.").0, Some(Engine::AppleFm));
    }

    #[test]
    fn long_text_goes_to_apple_translation_only() {
        let long = "word ".repeat(fm_max_chars("en", "zh-TW") / 5 + 1);
        let f = fake(OK, OK);
        let (hit, attempts) = chain_text(&f, &long);
        assert_eq!(hit, Some(Engine::AppleTranslation));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency], "長文目標繁中用 lowLatency 顯示");
        assert_eq!(f.engines(), vec![Engine::AppleTranslation]);
        assert!(matches!(attempts[0].error, ProviderError::Unavailable("too_long")));
    }

    #[test]
    fn long_text_never_goes_to_model_even_without_apple_translation() {
        // 外部審閱第 8 條（Kim 2026-12-14）：超過 AI 上限一律不送模型
        let long = "word ".repeat(fm_max_chars("en", "zh-TW") / 5 + 1);
        for (at_error, want) in [
            // 缺語言包、沒有 key → 提示下載語言包
            (ProviderError::NotInstalled, "系統設定"),
            // 舊系統（不支援）、沒有 key → 提示填 key
            (ProviderError::Unsupported, "API key"),
        ] {
            let f = fake(OK, (Err(clone_err(&at_error)), Ok("x")));
            let (hit, mut attempts) = chain_text(&f, &long);
            assert_eq!(hit, None);
            assert!(f.ran.lock().unwrap().is_empty(), "模型與 Apple Translation 都沒跑");
            assert!(matches!(attempts[0].error, ProviderError::Unavailable("too_long")));
            // translate_routed 之後的 MT 層（沒有 key）
            attempts.push(Attempt { engine: Engine::Mt(Provider::Google), error: ProviderError::MissingKey, ran: false });
            let e = pick_error(attempts).unwrap();
            assert!(e.user_message(providers::Surface::Glance).contains(want), "{}", e.user_message(providers::Surface::Glance));
        }
    }

    #[test]
    fn long_text_is_not_sent_to_ai_when_offline_mt_fails() {
        // 有 key 但離線：MT 失敗後的「未經比對 AI」退路（2.5）不可把超長文送進模型
        let long = "word ".repeat(fm_max_chars("en", "zh-TW") / 5 + 1);
        let f = fake(OK, (Err(ProviderError::NotInstalled), Ok("x")));
        let mut attempts = Vec::new();
        assert!(apple_chain_blocking(&f, "en", "zh-TW", &long, true, &mut attempts).is_none());
        attempts.push(Attempt { engine: Engine::Mt(Provider::Google), error: ProviderError::Network("offline".into()), ran: true });
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), None);
        // AI 上限以內照舊退回（2.5 不變）
        let f = fake(OK, (Err(ProviderError::NotInstalled), Ok("x")));
        let mut attempts = Vec::new();
        assert!(apple_chain_blocking(&f, "en", "zh-TW", "Meet at 3pm.", true, &mut attempts).is_none());
        attempts.push(Attempt { engine: Engine::Mt(Provider::Google), error: ProviderError::Network("offline".into()), ran: true });
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), Some(true));
    }

    #[test]
    fn text_at_limit_still_uses_model() {
        let at_limit = "a".repeat(fm_max_chars("en", "zh-TW"));
        let f = fake(OK, OK);
        assert_eq!(chain_text(&f, &at_limit).0, Some(Engine::AppleFm));
    }

    #[test]
    fn fm_failure_uses_parallel_apple_result() {
        let f = fake((Ok(()), Err(ProviderError::Timeout)), (Ok(()), Ok(APPLE)));
        let (hit, attempts) = chain_text(&f, SRC);
        assert_eq!(hit, Some(Engine::AppleTranslation));
        assert!(matches!(attempts[0].error, ProviderError::Timeout));
    }

    #[test]
    fn fm_unavailable_falls_to_apple_translation() {
        let f = fake((Err(ProviderError::Unavailable("apple_intelligence_off")), Ok("x")), OK);
        let (hit, attempts) = chain(&f);
        assert_eq!(hit, Some(Engine::AppleTranslation));
        assert_eq!(f.engines(), vec![Engine::AppleTranslation], "不可用的層不跑");
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity], "只剩 Apple Translation 時顯示 highFidelity");
        assert!(!attempts[0].ran);
    }

    #[test]
    fn fm_timeout_or_untranslated_falls_to_apple_translation() {
        for err in [ProviderError::Timeout, ProviderError::Untranslated, ProviderError::Unavailable("guardrail")] {
            let f = fake((Ok(()), Err(err)), OK);
            let (hit, attempts) = chain(&f);
            assert_eq!(hit, Some(Engine::AppleTranslation));
            assert!(attempts[0].ran);
        }
    }

    #[test]
    fn both_apple_fail_returns_none_with_attempts() {
        let f = fake((Ok(()), Err(ProviderError::Timeout)), (Err(ProviderError::NotInstalled), Ok("x")));
        let (hit, attempts) = chain(&f);
        assert_eq!(hit, None);
        assert_eq!(attempts.len(), 2);
    }

    #[test]
    fn same_language_skips_apple_entirely() {
        let f = fake(OK, OK);
        let mut attempts = Vec::new();
        assert!(apple_chain_blocking(&f, "zh", "zh-TW", "你好", false, &mut attempts).is_none());
        assert!(f.ran.lock().unwrap().is_empty());
        assert_eq!(attempts.len(), 2);
    }

    fn att(engine: Engine, error: ProviderError, ran: bool) -> Attempt {
        Attempt { engine, error, ran }
    }

    #[test]
    fn final_error_old_mac_without_key_asks_for_key() {
        let e = pick_error(vec![
            att(Engine::AppleFm, ProviderError::Unsupported, false),
            att(Engine::AppleTranslation, ProviderError::Unsupported, false),
            att(Engine::Mt(Provider::Google), ProviderError::MissingKey, false),
        ])
        .unwrap();
        assert!(matches!(e.error, ProviderError::MissingKey));
        assert!(e.user_message(providers::Surface::Glance).contains("Google"));
    }

    #[test]
    fn final_error_prefers_free_language_pack_over_key() {
        let e = pick_error(vec![
            att(Engine::AppleFm, ProviderError::Unavailable("apple_intelligence_off"), false),
            att(Engine::AppleTranslation, ProviderError::NotInstalled, false),
            att(Engine::Mt(Provider::Google), ProviderError::MissingKey, false),
        ])
        .unwrap();
        assert!(matches!(e.error, ProviderError::NotInstalled));
        assert_eq!(e.engine, Engine::AppleTranslation);
    }

    #[test]
    fn final_error_timeout_wins_and_says_retry() {
        let e = pick_error(vec![
            att(Engine::AppleFm, ProviderError::Timeout, true),
            att(Engine::AppleTranslation, ProviderError::NotInstalled, false),
            att(Engine::Mt(Provider::Google), ProviderError::Network("x".into()), true),
        ])
        .unwrap();
        assert!(matches!(e.error, ProviderError::Timeout));
        assert!(e.user_message(providers::Surface::Glance).contains("⌘C"));
    }

    #[test]
    fn final_error_reports_last_engine_that_ran() {
        let e = pick_error(vec![
            att(Engine::AppleFm, ProviderError::Untranslated, true),
            att(Engine::AppleTranslation, ProviderError::NotInstalled, false),
            att(Engine::Mt(Provider::Deepl), ProviderError::Api { status: 403, message: "x".into() }, true),
        ])
        .unwrap();
        assert_eq!(e.engine, Engine::Mt(Provider::Deepl));
        assert!(e.user_message(providers::Surface::Glance).contains("DeepL"));
    }

    #[test]
    fn direction_is_resolved_once_from_local_detection() {
        let mut s = Settings::default();
        s.lang_mode = LangMode::Pairing;
        s.my_lang = "zh-TW".into();
        s.counterpart_lang = "en".into();
        assert_eq!(resolve_direction(&s, "zh"), "en");
        assert_eq!(resolve_direction(&s, "en"), "zh-TW");
        assert_eq!(resolve_direction(&s, "ja"), "zh-TW");
        s.lang_mode = LangMode::Fixed;
        s.target_lang = "ja".into();
        assert_eq!(resolve_direction(&s, "en"), "ja");
    }

    #[test]
    fn engine_names_for_ui() {
        assert_eq!(Engine::AppleFm.display_name(), "Apple AI");
        assert_eq!(Engine::AppleTranslation.display_name(), "Apple 翻譯");
        assert_eq!(Engine::Mt(Provider::Google).display_name(), "Google");
    }

    // ---- 逾時（計畫 1.4）----

    #[test]
    fn timeouts_scale_with_length_and_stay_bounded() {
        use std::time::Duration;
        let fm = |n| engine_timeout(Engine::AppleFm, n);
        let at = |n| engine_timeout(Engine::AppleTranslation, n);
        // 短句不用等到 spike 的固定 15 秒
        assert_eq!(fm(20), Duration::from_millis(6_300));
        assert_eq!(at(20), Duration::from_millis(4_000));
        // 一般段落（300 字）：裝置端模型實測約 2.5 秒內；留給系統插隊的餘裕
        assert_eq!(fm(300), Duration::from_millis(10_500));
        assert_eq!(at(300), Duration::from_millis(4_500));
        // 越長越久，但有上限
        assert!(fm(600) > fm(300));
        assert_eq!(fm(5_000), Duration::from_secs(15));
        assert_eq!(at(5_000), Duration::from_secs(10));
        assert_eq!(engine_timeout(Engine::Mt(Provider::Google), 100), Duration::from_secs(10));
    }

    #[test]
    fn high_fidelity_waits_longer_than_low_latency() {
        use std::time::Duration;
        let hf = |n| apple_translation_timeout(Strategy::HighFidelity, n);
        let ll = |n| apple_translation_timeout(Strategy::LowLatency, n);
        // 實機驗收 7.3：500 字中翻英 highFidelity 約 5–6 秒，原本 5.5 秒必逾時
        assert_eq!(hf(500), Duration::from_millis(10_500));
        assert_eq!(hf(300), Duration::from_millis(7_500));
        assert_eq!(hf(20), Duration::from_millis(4_000), "短句下限 4 秒");
        assert_eq!(hf(2_000), Duration::from_secs(12), "上限 12 秒");
        // lowLatency 照原公式
        assert_eq!(ll(500), Duration::from_millis(5_500));
        assert_eq!(ll(20), engine_timeout(Engine::AppleTranslation, 20));
        assert_eq!(ll(5_000), Duration::from_secs(10));
    }

    // ---- 參照改 lowLatency（計畫 1.5，3b）----

    const HF: &str = "市議會於星期二開會，討論新的自行車道。幾位居民發言支持該計畫。";
    const LL: &str = "市議會星期二開會討論新自行車道。幾名居民發言支持這項計畫。";
    const HIJACK: &str = "海盜在海上航行，黃金閃閃發亮，風吹著帆布前進。";

    fn run_chain(f: &Fake) -> (Option<(Engine, String)>, Vec<Attempt>) {
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(f, "en", "zh-TW", SRC, false, &mut attempts).map(|h| (h.engine, h.tr.text));
        (hit, attempts)
    }

    #[test]
    fn ll_reference_ok_and_fm_kept_runs_no_hf() {
        let good = "市議會週二開會討論新的自行車道。幾位居民發言支持這項計畫。";
        let f = with_ll(fake((Ok(()), Ok(good)), (Ok(()), Ok(HF))), Ok(LL));
        assert_eq!(run_chain(&f).0, Some((Engine::AppleFm, good.into())));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
    }

    #[test]
    fn replaced_fm_shows_high_fidelity_not_low_latency() {
        let f = with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Ok(HF))), Ok(LL));
        let (hit, _) = run_chain(&f);
        assert_eq!(hit, Some((Engine::AppleTranslation, HF.into())));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency, Strategy::HighFidelity]);
    }

    #[test]
    fn fm_failure_also_shows_high_fidelity() {
        let f = with_ll(fake((Ok(()), Err(ProviderError::Timeout)), (Ok(()), Ok(HF))), Ok(LL));
        assert_eq!(run_chain(&f).0, Some((Engine::AppleTranslation, HF.into())));
    }

    #[test]
    fn hf_failure_after_replacement_falls_back_to_low_latency_text() {
        let f = with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Err(ProviderError::Timeout))), Ok(LL));
        assert_eq!(run_chain(&f).0, Some((Engine::AppleTranslation, LL.into())));
    }

    #[test]
    fn ll_failure_switches_to_hf_reference_and_is_cached() {
        // 例：法文→繁中 lowLatency 幾毫秒內回錯誤
        let f = with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Ok(HF))), Err(ProviderError::Unsupported));
        let (hit, _) = run_chain(&f);
        // 參照改用 highFidelity，被換掉時直接顯示它，不再多跑一次
        assert_eq!(hit, Some((Engine::AppleTranslation, HF.into())));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency, Strategy::HighFidelity]);
        assert!(f.cache.contains("en", "zh-TW"));
        // 第二次：同一語言對直接走 highFidelity，不重複失敗
        f.ran.lock().unwrap().clear();
        run_chain(&f);
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity]);
    }

    #[test]
    fn ll_timeout_tries_hf_but_is_not_cached() {
        let f = with_ll(fake(OK, (Ok(()), Ok(HF))), Err(ProviderError::Timeout));
        run_chain(&f);
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency, Strategy::HighFidelity]);
        assert!(!f.cache.contains("en", "zh-TW"), "逾時可能只是這次卡住");
    }

    #[test]
    fn both_strategies_fail_leaves_only_basic_checks() {
        // 參照拿不到：沒有數字的竄改擋不到（只剩沒翻＋數字檢查），AI 譯文照顯示
        let f = with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Err(ProviderError::Timeout))), Err(ProviderError::Unsupported));
        let (hit, attempts) = run_chain(&f);
        assert_eq!(hit.map(|(e, _)| e), Some(Engine::AppleFm));
        assert!(attempts.is_empty());
        // 數字被改仍會擋下；Apple Translation 也拿不到 → 退到 MT
        let f = with_ll(fake((Ok(()), Ok("下午9點見。")), (Ok(()), Err(ProviderError::Timeout))), Err(ProviderError::Unsupported));
        let mut attempts = Vec::new();
        assert!(apple_chain_blocking(&f, "en", "zh-TW", "Meet at 3pm.", false, &mut attempts).is_none());
        assert_eq!(attempts.len(), 2);
    }

    #[test]
    fn length_threshold_is_point_seven_of_reference() {
        // 參照 20 個可見字；AI 13 字（0.65）在舊門檻 0.6 會放行，新門檻 0.7 要換掉
        let reference = "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸";
        let ai = "甲乙丙丁戊己庚辛壬癸子丑寅";
        assert_eq!(
            providers::fm_guard::reject_reason("x", ai, Some(reference), "zh"),
            Some("too_short_vs_apple")
        );
        let ai_ok = "甲乙丙丁戊己庚辛壬癸子丑寅卯辰";
        assert_ne!(providers::fm_guard::reject_reason("x", ai_ok, Some(reference), "zh"), Some("too_short_vs_apple"));
    }

    // ---- AI 要有參照才當第 1 層（計畫 2.5）----

    fn hit_with_key(f: &Fake, text: &str, has_key: bool) -> (Option<Hit>, Vec<Attempt>) {
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(f, "en", "zh-TW", text, has_key, &mut attempts);
        (hit, attempts)
    }

    #[test]
    fn ai_with_reference_is_marked_verified() {
        let good = "市議會週二開會討論新的自行車道。幾位居民發言支持這項計畫。";
        for has_key in [false, true] {
            let f = fake((Ok(()), Ok(good)), (Ok(()), Ok(APPLE)));
            let hit = hit_with_key(&f, SRC, has_key).0.unwrap();
            assert_eq!((hit.engine, hit.origin, hit.pack_missing), (Engine::AppleFm, Origin::Ai, false));
        }
    }

    #[test]
    fn apple_translation_result_is_marked_apple() {
        let f = fake((Ok(()), Ok(HIJACK)), (Ok(()), Ok(APPLE)));
        assert_eq!(hit_with_key(&f, SRC, true).0.unwrap().origin, Origin::Apple);
    }

    #[test]
    fn no_reference_with_mt_key_skips_model_and_goes_to_mt() {
        // 26.4+ 缺語言包（或 26.0–26.3）：有 key → 模型不用跑，交給 MT
        let f = fake(OK, (Err(ProviderError::NotInstalled), Ok("x")));
        let (hit, attempts) = hit_with_key(&f, "Meet at 3pm.", true);
        assert!(hit.is_none());
        assert!(f.ran.lock().unwrap().is_empty(), "沒有參照時模型不用跑");
        assert!(matches!(attempts[0].error, ProviderError::Unavailable("no_reference")) && !attempts[0].ran);
        assert!(matches!(attempts[1].error, ProviderError::NotInstalled));
        // MT 也失敗時，最後顯示的是 MT 的錯誤，不是「沒有參照」
        let mut all = attempts;
        all.push(Attempt { engine: Engine::Mt(Provider::Google), error: ProviderError::Timeout, ran: true });
        assert_eq!(pick_error(all).unwrap().engine, Engine::Mt(Provider::Google));
    }

    #[test]
    fn no_reference_and_no_key_uses_unverified_ai() {
        // 缺語言包 → 標「未經比對」並提示下載語言包
        let f = fake((Ok(()), Ok("下午3點見。")), (Err(ProviderError::NotInstalled), Ok("x")));
        let hit = hit_with_key(&f, "Meet at 3pm.", false).0.unwrap();
        assert_eq!((hit.engine, hit.origin, hit.pack_missing), (Engine::AppleFm, Origin::AiUnverified, true));
        // 系統太舊（26.0–26.3，Apple Translation 不支援）→ 未經比對，但不提示語言包
        let f = fake((Ok(()), Ok("下午3點見。")), (Err(ProviderError::Unsupported), Ok("x")));
        let hit = hit_with_key(&f, "Meet at 3pm.", false).0.unwrap();
        assert_eq!((hit.origin, hit.pack_missing), (Origin::AiUnverified, false));
    }

    #[test]
    fn unverified_ai_still_gets_basic_checks() {
        let f = fake((Ok(()), Ok("下午9點見。")), (Err(ProviderError::NotInstalled), Ok("x")));
        assert!(hit_with_key(&f, "Meet at 3pm.", false).0.is_none());
    }

    #[test]
    fn reference_failing_at_runtime_prefers_mt_when_key_exists() {
        // Apple Translation 顯示可用，但這次兩種策略都失敗 → 沒有參照
        let mk = || with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Err(ProviderError::Timeout))), Err(ProviderError::Unsupported));
        let (hit, attempts) = hit_with_key(&mk(), SRC, true);
        assert!(hit.is_none());
        assert!(matches!(attempts[0].error, ProviderError::Unavailable("no_reference")) && attempts[0].ran);
        // 沒有 key：AI 譯文照顯示，但標「未經比對」（不是缺語言包，不提示下載）
        let hit = hit_with_key(&mk(), SRC, false).0.unwrap();
        assert_eq!((hit.origin, hit.pack_missing), (Origin::AiUnverified, false));
    }

    #[test]
    fn model_unavailable_is_unaffected_by_key() {
        // 模型不可用時本來就只剩 Apple Translation，與有沒有 key 無關
        let f = fake((Err(ProviderError::Unavailable("apple_intelligence_off")), Ok("x")), (Ok(()), Ok(APPLE)));
        assert_eq!(hit_with_key(&f, SRC, true).0.unwrap().origin, Origin::Apple);
    }

    // ---- 「改用 Apple 翻譯」（計畫 2.3／2.6）----

    #[test]
    fn use_apple_runs_high_fidelity_only() {
        let f = fake((Ok(()), Ok(HIJACK)), (Ok(()), Ok(HF)));
        let tr = apple_only_blocking(&f, "en", "zh-TW", SRC).unwrap();
        assert_eq!(tr.text, HF);
        assert_eq!(f.engines(), vec![Engine::AppleTranslation], "不再跑模型");
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity]);
    }

    #[test]
    fn use_apple_reports_why_it_failed() {
        let f = fake(OK, (Err(ProviderError::NotInstalled), Ok("x")));
        let e = apple_only_blocking(&f, "en", "zh-TW", SRC).unwrap_err();
        assert!(matches!(e.error, ProviderError::NotInstalled));
        assert!(f.ran.lock().unwrap().is_empty());
        let f = fake(OK, (Ok(()), Err(ProviderError::Timeout)));
        let e = apple_only_blocking(&f, "en", "zh-TW", SRC).unwrap_err();
        assert!(e.user_message(providers::Surface::Glance).contains("Apple 翻譯"));
    }

    // ---- Workbench 打字預覽（計畫 2.9）----

    fn preview(f: &Fake, src: &str) -> Preview {
        preview_blocking(f, src, "zh-TW", SRC)
    }

    fn shown(p: &Preview) -> Option<&str> {
        match p {
            Preview::Shown { tr, .. } => Some(tr.text.as_str()),
            _ => None,
        }
    }

    #[test]
    fn preview_uses_fast_mode_and_never_the_model() {
        let f = with_ll(fake(OK, (Ok(()), Ok(HF))), Ok(LL));
        assert_eq!(shown(&preview(&f, "en")), Some(LL));
        assert_eq!(f.engines(), vec![Engine::AppleTranslation], "預覽不跑模型");
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
    }

    #[test]
    fn preview_never_sends_high_fidelity() {
        // Kim 2026-12-14：highFidelity 送出就取消不了、會卡住全系統翻譯佇列（issues #24）
        // ① lowLatency 不支援（法文等）：沒有快速模式，記住語言對；之後的預覽連 lowLatency 都不送
        let f = with_ll(fake(OK, (Ok(()), Ok(HF))), Err(ProviderError::Unsupported));
        assert!(matches!(preview(&f, "en"), Preview::NoFastMode));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
        assert!(f.cache.contains("en", "zh-TW"), "語言對快取與 Glance 共用");
        f.ran.lock().unwrap().clear();
        assert!(matches!(preview(&f, "en"), Preview::NoFastMode));
        assert!(f.at_runs().is_empty());
        // ② lowLatency 逾時：不補送 highFidelity，也不記
        let f = with_ll(fake(OK, (Ok(()), Ok(HF))), Err(ProviderError::Timeout));
        assert!(matches!(preview(&f, "en"), Preview::NoFastMode));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
        assert!(!f.cache.contains("en", "zh-TW"));
        // ③ Glance 已記住不支援的語言對：預覽不送任何 Apple Translation
        let f = fake(OK, (Ok(()), Ok(HF)));
        f.cache.insert("en", "zh-TW");
        assert!(matches!(preview(&f, "en"), Preview::NoFastMode));
        assert!(f.at_runs().is_empty());
    }

    #[test]
    fn preview_of_mid_length_cjk_to_english_is_low_latency_only() {
        // 301–500 字中翻英：完整翻譯才送 highFidelity，預覽只送 lowLatency
        let f = with_ll(fake(OK, (Ok(()), Ok("High fidelity."))), Ok("Fast."));
        let text = "字".repeat(400);
        assert_eq!(shown(&preview_blocking(&f, "zh", "en", &text)), Some("Fast."));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
        // 同一段的完整翻譯：跳過模型、走 highFidelity
        f.ran.lock().unwrap().clear();
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(&f, "zh", "en", &text, false, &mut attempts).map(|h| h.tr.text);
        assert_eq!(hit.as_deref(), Some("High fidelity."));
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity]);
    }

    fn final_flag(p: &Preview) -> Option<bool> {
        match p {
            Preview::Shown { is_final, .. } => Some(*is_final),
            _ => None,
        }
    }

    #[test]
    fn long_text_to_hant_preview_is_final() {
        // issues #29：英翻繁中超過 AI 上限，完整翻譯也只跑同一個快速模式 → 預覽就是最終結果
        let f = with_ll(fake(OK, (Ok(()), Ok(HF))), Ok(LL));
        let long = "a".repeat(fm_max_chars("en", "zh-TW") + 1);
        assert_eq!(final_flag(&preview_blocking(&f, "en", "zh-TW", &long)), Some(true));
        // 同一段的完整翻譯確實只跑 lowLatency、得到同一份譯文
        f.ran.lock().unwrap().clear();
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(&f, "en", "zh-TW", &long, true, &mut attempts).map(|h| h.tr.text);
        assert_eq!(hit.as_deref(), Some(LL));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
    }

    #[test]
    fn preview_is_not_final_when_the_full_translation_differs() {
        let f = with_ll(fake(OK, (Ok(()), Ok(HF))), Ok(LL));
        // 一般長度：完整翻譯還要跑 AI＋比對
        assert_eq!(final_flag(&preview(&f, "en")), Some(false));
        let at_limit = "a".repeat(fm_max_chars("en", "zh-TW"));
        assert_eq!(final_flag(&preview_blocking(&f, "en", "zh-TW", &at_limit)), Some(false));
        // 中日韓→英文 301–500 字：完整翻譯走 highFidelity
        let mid = "字".repeat(400);
        assert_eq!(final_flag(&preview_blocking(&f, "zh", "en", &mid)), Some(false));
        // 模型不能用（沒開 Apple Intelligence）：長文完整翻譯走 highFidelity，跟預覽不同
        let f = with_ll(fake((Err(ProviderError::Unsupported), Ok("x")), (Ok(()), Ok(HF))), Ok(LL));
        let long = "a".repeat(fm_max_chars("en", "zh-TW") + 1);
        assert_eq!(final_flag(&preview_blocking(&f, "en", "zh-TW", &long)), Some(false));
    }

    #[test]
    fn mt_preview_is_final() {
        // MT 預覽：完整翻譯也只會打同一個 MT
        assert!(preview_final(Origin::Mt, false));
        assert!(preview_final(Origin::Apple, true));
        assert!(!preview_final(Origin::Apple, false));
        assert!(!preview_final(Origin::Ai, true));
        assert!(!preview_final(Origin::AiUnverified, true));
    }

    #[test]
    fn preview_without_apple_translation_is_unavailable() {
        // 缺語言包、舊系統：Apple Translation 不可用（完整翻譯會讓給 MT）
        for e in [ProviderError::NotInstalled, ProviderError::Unsupported] {
            let f = fake(OK, (Err(clone_err(&e)), Ok("x")));
            assert!(matches!(preview(&f, "en"), Preview::Unavailable(ref got) if std::mem::discriminant(got) == std::mem::discriminant(&e)));
            assert!(f.ran.lock().unwrap().is_empty(), "沒有 Apple Translation 也不改跑模型");
        }
        // 同一種語言：當作 Apple Translation 不可用（完整翻譯同樣讓給 MT），也不跑任何 Apple 引擎
        let f = fake(OK, OK);
        assert!(matches!(preview(&f, "zh"), Preview::Unavailable(ProviderError::Unsupported)));
        assert!(f.ran.lock().unwrap().is_empty());
    }

    #[test]
    fn preview_uses_mt_only_when_the_full_translation_would() {
        // 外部審閱第 1 條：Apple Translation 可用、只是沒快速模式 → 完整翻譯仍走本機，預覽不送 MT
        use EnginePref::*;
        for has_key in [true, false] {
            for pref in [LocalFirst, LocalOnly] {
                assert_eq!(preview_next(&Preview::NoFastMode, pref, has_key), PreviewNext::NoPreview, "{pref:?} {has_key}");
            }
        }
        // Apple Translation 不可用（舊系統、缺語言包）：自動＋有 key 才 MT
        for e in [ProviderError::Unsupported, ProviderError::NotInstalled] {
            let u = Preview::Unavailable(e);
            assert_eq!(preview_next(&u, LocalFirst, true), PreviewNext::Mt);
            assert_eq!(preview_next(&u, LocalFirst, false), PreviewNext::NoPreview);
            assert_eq!(preview_next(&u, LocalOnly, true), PreviewNext::NoPreview, "鎖定 Apple 不送 MT");
        }
    }

    #[test]
    fn same_language_preview_uses_mt_only_like_the_full_translation() {
        // Kim 2026-12-14：同語言（固定目標繁中、原文中文）完整翻譯本來就走 MT
        let f = fake(OK, OK);
        let p = preview(&f, "zh");
        assert_eq!(preview_next(&p, EnginePref::LocalFirst, true), PreviewNext::Mt, "自動＋有 key → MT");
        assert_eq!(preview_next(&p, EnginePref::LocalFirst, false), PreviewNext::NoPreview, "自動＋沒 key → 不預覽");
        assert_eq!(preview_next(&p, EnginePref::LocalOnly, true), PreviewNext::NoPreview, "鎖定 Apple → 不送 MT");
        // 完整翻譯也是同樣讓給 MT（與預覽一致）
        let mut attempts = Vec::new();
        assert!(apple_chain_blocking(&f, "zh", "zh-TW", "今天開會", true, &mut attempts).is_none());
        assert!(f.ran.lock().unwrap().is_empty());
    }

    #[test]
    fn manual_mt_preview_goes_straight_to_mt() {
        // 手動 MT：預覽不碰 Apple，直接 MT（沒有 key → 回 MT 的「尚未設定 key」）
        let s = Settings::default();
        let client = reqwest::Client::new();
        let r = tauri::async_runtime::block_on(translate_preview(
            &s, EnginePref::Mt, Provider::Google, None, &client, "Hello there, how are you?",
        ));
        let e = r.err().expect("no key");
        assert_eq!(e.engine, Engine::Mt(Provider::Google));
        assert!(matches!(e.error, ProviderError::MissingKey));
    }

    // ---- 有 key 但 MT 失敗：自動模式退回未經比對的 AI（Kim 2026-12-13）----

    fn no_reference_then_mt_failed(fm_ran: bool, at_error: ProviderError) -> Vec<Attempt> {
        vec![
            att(Engine::AppleFm, ProviderError::Unavailable("no_reference"), fm_ran),
            att(Engine::AppleTranslation, at_error, false),
            att(Engine::Mt(Provider::Google), ProviderError::Network("offline".into()), true),
        ]
    }

    #[test]
    fn auto_mode_falls_back_to_unverified_ai_when_mt_fails() {
        // 缺語言包、MT 離線 → 退回 AI，並提示下載語言包
        let attempts = no_reference_then_mt_failed(false, ProviderError::NotInstalled);
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), Some(true));
        // 系統太舊（不支援）→ 退回 AI，不提示語言包
        let attempts = no_reference_then_mt_failed(false, ProviderError::Unsupported);
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), Some(false));
        // 參照這次執行失敗、AI 譯文被讓給 MT → 一樣退回
        let attempts = no_reference_then_mt_failed(true, ProviderError::Timeout);
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), Some(false));
    }

    #[test]
    fn manual_mt_mode_never_falls_back_to_ai() {
        let attempts = no_reference_then_mt_failed(false, ProviderError::NotInstalled);
        assert_eq!(unverified_ai_fallback(EnginePref::Mt, &attempts), None);
        let attempts = vec![att(Engine::Mt(Provider::Deepl), ProviderError::Timeout, true)];
        assert_eq!(unverified_ai_fallback(EnginePref::Mt, &attempts), None);
    }

    #[test]
    fn no_fallback_when_ai_was_not_held_for_mt() {
        // AI 是被防線擋下（不是讓給 MT）→ 不可拿回來顯示
        let attempts = vec![
            att(Engine::AppleFm, ProviderError::Untranslated, true),
            att(Engine::AppleTranslation, ProviderError::Timeout, true),
            att(Engine::Mt(Provider::Google), ProviderError::Network("x".into()), true),
        ];
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), None);
        // 模型本身不可用 → 沒得退
        let attempts = vec![
            att(Engine::AppleFm, ProviderError::Unavailable("apple_intelligence_off"), false),
            att(Engine::AppleTranslation, ProviderError::NotInstalled, false),
            att(Engine::Mt(Provider::Google), ProviderError::Network("x".into()), true),
        ];
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), None);
        // 沒有 key（MT 沒真的跑）：鏈裡本來就已直接用未經比對的 AI，這裡不再重跑
        let mut attempts = no_reference_then_mt_failed(false, ProviderError::NotInstalled);
        attempts[2] = att(Engine::Mt(Provider::Google), ProviderError::MissingKey, false);
        assert_eq!(unverified_ai_fallback(EnginePref::LocalFirst, &attempts), None);
    }

    #[test]
    fn unverified_fallback_runs_model_with_basic_checks() {
        let f = fake((Ok(()), Ok("下午3點見。")), (Err(ProviderError::NotInstalled), Ok("x")));
        let hit = unverified_ai_blocking(&f, "en", "zh-TW", "Meet at 3pm.", true).unwrap();
        assert_eq!((hit.engine, hit.origin, hit.pack_missing), (Engine::AppleFm, Origin::AiUnverified, true));
        assert_eq!(f.engines(), vec![Engine::AppleFm], "不跑 Apple Translation");
        // 數字被改 → 不顯示
        let f = fake((Ok(()), Ok("下午9點見。")), (Err(ProviderError::NotInstalled), Ok("x")));
        let a = unverified_ai_blocking(&f, "en", "zh-TW", "Meet at 3pm.", true).unwrap_err();
        assert!(matches!(a.error, ProviderError::Untranslated) && a.ran);
    }

    #[test]
    fn failed_fallback_still_reports_the_mt_error() {
        let mut attempts = no_reference_then_mt_failed(false, ProviderError::NotInstalled);
        let n = attempts.len();
        attempts.insert(n - 1, att(Engine::AppleFm, ProviderError::Untranslated, true));
        let e = pick_error(attempts).unwrap();
        assert_eq!(e.engine, Engine::Mt(Provider::Google));
    }

    // ---- 長文上限依翻譯方向（計畫 1.7b）----

    #[test]
    fn long_text_limits_follow_translation_direction() {
        assert_eq!(fm_max_chars("zh", "en"), 300);
        assert_eq!(fm_max_chars("ja", "en"), 300);
        assert_eq!(fm_max_chars("ko", "en"), 300);
        assert_eq!(fm_max_chars("zh", "fr"), 300, "其他拉丁語系同樣膨脹");
        assert_eq!(fm_max_chars("en", "zh-TW"), 1_000);
        assert_eq!(fm_max_chars("ja", "zh-TW"), 500);
        assert_eq!(fm_max_chars("ko", "zh-TW"), 500);
        assert_eq!(fm_max_chars("fr", "zh-TW"), 500);
        assert_eq!(fm_max_chars("de", "en"), 500);
    }

    #[test]
    fn exactly_at_limit_uses_ai_and_one_more_goes_to_apple_translation() {
        for (src, tgt, unit) in [("zh", "en", "字"), ("en", "zh-TW", "a"), ("ja", "zh-TW", "あ"), ("fr", "zh-TW", "é")] {
            let limit = fm_max_chars(src, tgt);
            for (n, want) in [(limit, Engine::AppleFm), (limit + 1, Engine::AppleTranslation)] {
                // 假譯文要是目標語言，否則會被「沒翻」檢查換掉
                let out = if tgt == "en" { "This is the translated text." } else { "這是翻譯好的文字。" };
                let f = fake((Ok(()), Ok(out)), (Ok(()), Ok(out)));
                let mut attempts = Vec::new();
                let text = unit.repeat(n);
                let hit = apple_chain_blocking(&f, src, tgt, &text, false, &mut attempts).map(|h| h.engine);
                assert_eq!(hit, Some(want), "{src}->{tgt} {n} chars");
                if want == Engine::AppleTranslation {
                    assert!(matches!(attempts[0].error, ProviderError::Unavailable("too_long")));
                    assert!(!f.engines().contains(&Engine::AppleFm), "超過上限不跑模型");
                }
            }
        }
    }

    // ---- 長文跳過 AI：目標繁中顯示 lowLatency（Kim 2026-12-14）----

    fn long_chain(f: &Fake, src: &str, tgt: &str, text: &str) -> (Option<(Engine, String)>, Vec<Attempt>) {
        let mut attempts = Vec::new();
        let hit = apple_chain_blocking(f, src, tgt, text, false, &mut attempts).map(|h| (h.engine, h.tr.text));
        (hit, attempts)
    }

    #[test]
    fn long_text_to_traditional_chinese_shows_low_latency() {
        let f = with_ll(fake(OK, (Ok(()), Ok("高品質"))), Ok("快速"));
        for (src, unit) in [("en", "a"), ("ja", "あ"), ("ko", "한")] {
            f.ran.lock().unwrap().clear();
            let text = unit.repeat(fm_max_chars(src, "zh-TW") + 1);
            let (hit, _) = long_chain(&f, src, "zh-TW", &text);
            assert_eq!(hit, Some((Engine::AppleTranslation, "快速".into())), "{src}->zh-TW");
            assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
        }
    }

    #[test]
    fn long_text_to_english_keeps_high_fidelity() {
        let f = with_ll(fake(OK, (Ok(()), Ok("High fidelity."))), Ok("Fast."));
        let text = "字".repeat(fm_max_chars("zh", "en") + 1);
        let (hit, _) = long_chain(&f, "zh", "en", &text);
        assert_eq!(hit, Some((Engine::AppleTranslation, "High fidelity.".into())));
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity]);
    }

    #[test]
    fn long_text_low_latency_unsupported_falls_back_to_high_fidelity_and_remembers() {
        let f = with_ll(fake(OK, (Ok(()), Ok("高品質"))), Err(ProviderError::Unsupported));
        let text = "é".repeat(fm_max_chars("fr", "zh-TW") + 1);
        let (hit, _) = long_chain(&f, "fr", "zh-TW", &text);
        assert_eq!(hit, Some((Engine::AppleTranslation, "高品質".into())));
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency, Strategy::HighFidelity]);
        assert!(f.cache.contains("fr", "zh-TW"));
        f.ran.lock().unwrap().clear();
        long_chain(&f, "fr", "zh-TW", &text);
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity], "記住後直接 highFidelity");
    }

    #[test]
    fn long_text_low_latency_timeout_does_not_queue_high_fidelity() {
        let f = with_ll(fake(OK, (Ok(()), Ok("高品質"))), Err(ProviderError::Timeout));
        let text = "a".repeat(fm_max_chars("en", "zh-TW") + 1);
        let (hit, attempts) = long_chain(&f, "en", "zh-TW", &text);
        assert_eq!(hit, None);
        assert_eq!(f.at_runs(), vec![Strategy::LowLatency]);
        assert!(matches!(attempts.last().unwrap().error, ProviderError::Timeout));
        assert!(!f.cache.contains("en", "zh-TW"), "逾時不記");
    }

    #[test]
    fn normal_length_replaced_ai_still_shows_high_fidelity() {
        // 只改長文那條：一般長度 AI 被換掉時仍顯示 highFidelity
        let f = with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Ok(HF))), Ok("市議會在星期二開會，討論新的自行車道。幾位居民發言支持這項計畫。"));
        let (hit, _) = run_chain(&f);
        assert_eq!(hit.map(|(_, t)| t), Some(HF.to_string()));
    }

    // ---- 中日韓→拉丁語系長文分流（Kim 2026-12-14，issues #24）----

    #[test]
    fn length_route_for_cjk_to_latin_long_text() {
        use EnginePref::*;
        let n = LOCAL_MAX_CJK_TO_LATIN;
        // 自動＋有 key → MT；自動＋無 key → 提示
        assert_eq!(length_route(LocalFirst, "zh", "en", n + 1, true), LengthRoute::MtOnly);
        assert_eq!(length_route(LocalFirst, "zh", "en", n + 1, false), LengthRoute::TooLong);
        // 手動鎖 Apple：有 key 也不送 MT
        assert_eq!(length_route(LocalOnly, "zh", "en", n + 1, true), LengthRoute::TooLong);
        assert_eq!(length_route(LocalOnly, "ja", "en", n + 1, false), LengthRoute::TooLong);
        // 手動指定 MT 照 MT 規則
        assert_eq!(length_route(Mt, "zh", "en", n + 1, true), LengthRoute::Normal);
        assert_eq!(length_route(Mt, "zh", "en", n + 1, false), LengthRoute::Normal);
        // 剛好 500 字照一般流程（301–500 走 Apple Translation highFidelity）
        for pref in [LocalFirst, LocalOnly] {
            assert_eq!(length_route(pref, "zh", "en", n, false), LengthRoute::Normal);
        }
        // 日／韓 → 其他拉丁語系同樣適用
        assert_eq!(length_route(LocalFirst, "ko", "fr", n + 1, false), LengthRoute::TooLong);
        assert_eq!(length_route(LocalFirst, "ja", "en", n + 1, true), LengthRoute::MtOnly);
        // 其他方向不變：→繁中、英→其他
        assert_eq!(length_route(LocalFirst, "en", "zh-TW", 2_000, false), LengthRoute::Normal);
        assert_eq!(length_route(LocalFirst, "ja", "zh-TW", 2_000, false), LengthRoute::Normal);
        assert_eq!(length_route(LocalOnly, "en", "fr", 2_000, true), LengthRoute::Normal);
    }

    #[test]
    fn too_long_message_tells_user_how_to_proceed() {
        let m = too_long_error(false).user_message(providers::Surface::Glance);
        assert_eq!(m, "超過本機長文上限（500 字），請分段處理，或於設定填入 API Key 解鎖");
    }

    fn zh_long() -> String {
        // 中文、超過 500 字（本機判斷來源＝中文，配對模式翻英文）
        "今天的會議討論新版本的發布時程與測試計畫。".repeat(30)
    }

    #[test]
    fn long_cjk_to_english_without_key_returns_hint_without_any_engine() {
        // 不送任何引擎（沒有 key：MT 也不會被呼叫），Glance／Workbench 完整翻譯與預覽都直接回提示
        let text = zh_long();
        assert!(text.chars().count() > LOCAL_MAX_CJK_TO_LATIN);
        let s = Settings::default();
        let client = reqwest::Client::new();
        for pref in [EnginePref::LocalFirst, EnginePref::LocalOnly] {
            let full = tauri::async_runtime::block_on(translate_routed(&s, pref, Provider::Google, None, &client, &text));
            assert!(matches!(full.err().map(|e| e.error), Some(ProviderError::TooLongForLocal { .. })), "{pref:?} full");
            let pv = tauri::async_runtime::block_on(translate_preview(&s, pref, Provider::Google, None, &client, &text));
            assert!(matches!(pv.err().map(|e| e.error), Some(ProviderError::TooLongForLocal { .. })), "{pref:?} preview");
        }
    }

    #[test]
    fn apple_lock_with_key_still_returns_hint_and_never_calls_mt() {
        // 有 key（假的）但鎖定 Apple：回提示；若送了 MT 會是網路／API 錯誤而不是 TooLongForLocal
        let text = zh_long();
        let s = Settings::default();
        let client = reqwest::Client::new();
        let full = tauri::async_runtime::block_on(translate_routed(
            &s, EnginePref::LocalOnly, Provider::Google, Some("not-a-real-key"), &client, &text,
        ));
        assert!(matches!(full.err().map(|e| e.error), Some(ProviderError::TooLongForLocal { .. })));
        let pv = tauri::async_runtime::block_on(translate_preview(
            &s, EnginePref::LocalOnly, Provider::Google, Some("not-a-real-key"), &client, &text,
        ));
        assert!(matches!(pv.err().map(|e| e.error), Some(ProviderError::TooLongForLocal { .. })));
    }

    // ---- 同語言＋沒有 key（實機驗收 7.3）----

    #[test]
    fn same_language_without_key_says_no_translation_needed() {
        use EnginePref::*;
        let e = same_language_error(LocalFirst, "zh", "zh-TW", false).expect("同語言＋沒 key");
        assert_eq!(e.user_message(providers::Surface::Glance), "原文已經是繁體中文，不需要翻譯");
        assert_eq!(e.user_message(providers::Surface::Workbench), "原文已經是繁體中文，不需要翻譯", "兩邊一致");
        // 依目標語言動態顯示
        let e = same_language_error(LocalFirst, "en", "en", false).unwrap();
        assert_eq!(e.user_message(providers::Surface::Glance), "原文已經是英文，不需要翻譯");
        let e = same_language_error(LocalFirst, "ja", "ja", false).unwrap();
        assert!(e.user_message(providers::Surface::Glance).contains("日文"));
        // 鎖定 Apple：有 key 也不送 MT → 同樣提示
        assert!(same_language_error(LocalOnly, "zh", "zh-TW", true).is_some());
        // 有 key（自動／手動 MT）：照 D14 交給 MT
        assert!(same_language_error(LocalFirst, "zh", "zh-TW", true).is_none());
        assert!(same_language_error(Mt, "zh", "zh-CN", true).is_none());
        // 不同語言不受影響
        assert!(same_language_error(LocalFirst, "en", "zh-TW", false).is_none());
    }

    #[test]
    fn same_language_without_key_is_not_reported_as_missing_key() {
        let s = Settings { lang_mode: LangMode::Fixed, target_lang: "zh-TW".into(), ..Settings::default() };
        let client = reqwest::Client::new();
        let r = tauri::async_runtime::block_on(translate_routed(
            &s, EnginePref::LocalFirst, Provider::Google, None, &client, "今天下午三點開會，請準時出席。",
        ));
        let e = r.err().expect("同語言沒 key");
        assert!(matches!(e.error, ProviderError::SameLanguage(_)));
        assert!(!e.user_message(providers::Surface::Glance).contains("API key"));
    }

    // ---- 雲端優先（Kim 2026-12-14：D14 修訂，review-bridge 10.2／11）----

    #[test]
    fn effective_pref_follows_engine_order_and_key() {
        use EngineOrder as O;
        use EnginePref as P;
        assert_eq!(effective_pref(O::Auto, true), P::CloudFirst, "自動＋有 key → 雲端優先");
        assert_eq!(effective_pref(O::Auto, false), P::LocalFirst, "自動＋沒 key → 本機優先");
        for has_key in [true, false] {
            assert_eq!(effective_pref(O::LocalFirst, has_key), P::LocalFirst);
            assert_eq!(effective_pref(O::LocalOnly, has_key), P::LocalOnly, "僅限本機：有 key 也不送 MT");
        }
        // 舊設定檔（沒有 engine_order）＋已填 key → 雲端優先（Q1）；DeepL key 同樣算（Q7）
        let s = Settings { provider: Provider::Deepl, deepl_key_set: true, ..Settings::default() };
        assert_eq!(pref_for(&s), P::CloudFirst);
        // 有 key 的是沒選的那個服務：送不出去，不算有 key
        let s = Settings { provider: Provider::Deepl, google_key_set: true, ..Settings::default() };
        assert_eq!(pref_for(&s), P::LocalFirst);
        // 設定說有 key、這次卻拿不到：雲端優先退成本機優先
        assert_eq!(P::CloudFirst.with_key(false), P::LocalFirst);
        assert_eq!(P::CloudFirst.with_key(true), P::CloudFirst);
        assert_eq!(P::LocalOnly.with_key(true), P::LocalOnly);
    }

    #[test]
    fn cloud_first_does_not_prewarm_the_model() {
        assert!(!should_prewarm(EnginePref::CloudFirst));
        assert!(should_prewarm(EnginePref::LocalFirst));
        assert!(should_prewarm(EnginePref::LocalOnly));
    }

    fn mt_ok() -> Routed {
        Routed {
            fallback_notice: None,
            text: "雲端譯文".into(),
            detected_source: Some("en".into()),
            target_lang: "zh-TW".into(),
            engine: "Google".into(),
            origin: Origin::Mt,
            source_lang: "en".into(),
            pack_missing: false,
        }
    }

    /// 不關心載入中狀態文字的測試用。
    fn outcome(f: &Fake, src: &str, tgt: &str, text: &str, mt: Result<Routed, Attempt>) -> Result<Routed, RouteError> {
        cloud_first_outcome(f, src, tgt, text, mt, |_| {})
    }

    fn mt_failed(error: ProviderError) -> Result<Routed, Attempt> {
        Err(att(Engine::Mt(Provider::Google), error, true))
    }

    fn api_err(status: u16, message: &str) -> ProviderError {
        ProviderError::Api { status, message: message.into() }
    }

    #[test]
    fn cloud_first_success_never_touches_local_engines() {
        let f = fake(OK, OK);
        let r = outcome(&f, "en", "zh-TW", "hello", Ok(mt_ok())).ok().unwrap();
        assert_eq!((r.origin, r.text.as_str(), r.fallback_notice), (Origin::Mt, "雲端譯文", None));
        assert!(f.ran.lock().unwrap().is_empty(), "MT 成功就不跑本機");
    }

    #[test]
    fn cloud_first_falls_back_to_local_on_every_mt_error() {
        // Q4：斷網、逾時（reqwest 逾時也是 Network）、5xx、額度用完、key 無效、看不懂回應，全部退回本機
        let cases = [
            (ProviderError::Network("offline".into()), "連不上 Google，已改用本機翻譯"),
            (ProviderError::Network("operation timed out".into()), "連不上 Google，已改用本機翻譯"),
            (api_err(503, "x"), "Google 服務暫時無法使用，已改用本機翻譯"),
            (api_err(500, "x"), "Google 服務暫時無法使用，已改用本機翻譯"),
            (api_err(429, "Quota exceeded"), "Google 額度已用完或請求過多，已改用本機翻譯 — 請到設定檢查"),
            (api_err(400, "API key not valid. Please pass a valid API key."), "Google API key 無效，已改用本機翻譯 — 請到設定檢查"),
            (api_err(403, "x"), "Google API key 無效，已改用本機翻譯 — 請到設定檢查"),
            (ProviderError::Parse("x".into()), "Google 暫時無法使用，已改用本機翻譯"),
        ];
        for (error, notice) in cases {
            let f = fake(OK, OK);
            let code = error.log_code();
            let r = outcome(&f, "en", "zh-TW", "hello", mt_failed(error)).ok().unwrap_or_else(|| panic!("{code}"));
            assert_eq!(r.origin, Origin::Ai, "{code}：本機完整流程（AI＋比對）");
            assert_eq!(r.fallback_notice.as_deref(), Some(notice), "{code}");
        }
    }

    #[test]
    fn cloud_first_fallback_keeps_the_injection_guard() {
        // 退回本機時照常「同時翻＋事後比對」：被注入的 AI 譯文照樣換成 Apple 翻譯
        let f = with_ll(fake((Ok(()), Ok(HIJACK)), (Ok(()), Ok(HF))), Ok("市議會在星期二開會，討論新的自行車道。幾位居民發言支持這項計畫。"));
        let r = outcome(&f, "en", "zh-TW", SRC, mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
        assert_eq!((r.origin, r.text.as_str()), (Origin::Apple, HF));
        assert!(r.fallback_notice.is_some());
        assert!(f.engines().contains(&Engine::AppleFm) && f.at_runs().contains(&Strategy::LowLatency), "同時翻");
    }

    #[test]
    fn cloud_first_fallback_without_reference_is_marked_unverified() {
        // 缺語言包：沒有參照 → 「Apple AI（未經比對）」＋提示下載（當作沒有 key，不再讓給 MT）
        let f = fake(OK, (Err(ProviderError::NotInstalled), Ok("x")));
        let r = outcome(&f, "en", "zh-TW", "hello", mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
        assert_eq!((r.origin, r.pack_missing), (Origin::AiUnverified, true));
        assert_eq!(f.engines(), vec![Engine::AppleFm]);
    }

    #[test]
    fn cloud_first_fallback_respects_the_local_long_text_limit() {
        // #24：中日韓→拉丁語系超過 500 字，雲端失敗也不送本機（系統翻譯佇列保護），回合併訊息
        let f = fake(OK, OK);
        let text = zh_long();
        let e = outcome(&f, "zh", "en", &text, mt_failed(ProviderError::Network("x".into()))).err().unwrap();
        assert!(f.ran.lock().unwrap().is_empty(), "不送任何本機引擎");
        assert!(e.is_too_long_for_local());
        assert_eq!(e.engine, Engine::Mt(Provider::Google), "以雲端錯誤為主");
        assert_eq!(e.user_message(providers::Surface::Glance), "連不上 Google，本機一次最多翻 500 字 — 請檢查網路或分段處理");
        // 301–500 字照本機規則（highFidelity），不受影響
        let f = fake(OK, (Ok(()), Ok("Translated text here.")));
        let mid = "字".repeat(LOCAL_MAX_CJK_TO_LATIN);
        let r = outcome(&f, "zh", "en", &mid, mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
        assert_eq!(r.origin, Origin::Apple);
        assert_eq!(f.at_runs(), vec![Strategy::HighFidelity]);
        // 長文翻繁中：退回本機照 #24 用快速模式
        let f = with_ll(fake(OK, (Ok(()), Ok("高品質"))), Ok("快速"));
        let long_en = "a".repeat(fm_max_chars("en", "zh-TW") + 1);
        let r = outcome(&f, "en", "zh-TW", &long_en, mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
        assert_eq!(r.text, "快速");
    }

    #[test]
    fn fallback_skips_fm_only_for_cjk_to_latin_with_apple_translation() {
        let ok = Ok(());
        for (src, tgt) in [("zh", "en"), ("zh-Hant", "en"), ("ja", "en"), ("ko", "fr")] {
            assert!(fallback_skips_fm(src, tgt, &ok), "{src}->{tgt}");
        }
        for (src, tgt) in [("en", "zh-TW"), ("ja", "zh-TW"), ("en", "fr"), ("fr", "en")] {
            assert!(!fallback_skips_fm(src, tgt, &ok), "{src}->{tgt}");
        }
        // Apple 翻譯不能用（缺語言包）：照原流程，讓 Apple AI（未經比對）兜底
        assert!(!fallback_skips_fm("zh", "en", &Err(ProviderError::NotInstalled)));
    }

    #[test]
    fn cloud_first_fallback_cjk_to_latin_skips_apple_ai() {
        // #33 方案 B：中翻英退回本機不跑 Apple AI，直接 Apple 翻譯完整模式（不用會造字的快速模式）
        for src in ["zh", "ja"] {
            let f = with_ll(fake(OK, (Ok(()), Ok("Translated text."))), Ok("ll"));
            let r = outcome(&f, src, "en", "短句", mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
            assert_eq!((r.origin, r.text.as_str()), (Origin::Apple, "Translated text."), "{src}");
            assert_eq!(r.fallback_notice.as_deref(), Some("連不上 Google，已改用本機翻譯"));
            assert_eq!(f.engines(), vec![Engine::AppleTranslation], "{src}：不跑 Apple AI");
            assert_eq!(f.at_runs(), vec![Strategy::HighFidelity]);
        }
        // 完整模式失敗：以雲端錯誤為主，接本機原因
        let f = fake(OK, (Ok(()), Err(ProviderError::Timeout)));
        let e = outcome(&f, "zh", "en", "短句", mt_failed(ProviderError::Network("x".into()))).err().unwrap();
        assert_eq!(e.engine, Engine::Mt(Provider::Google));
        assert!(matches!(e.local.as_deref().map(|l| &l.error), Some(ProviderError::Timeout)));
        // 缺語言包：照原流程 → Apple AI（未經比對）
        let f = fake((Ok(()), Ok("Translated text.")), (Err(ProviderError::NotInstalled), Ok("x")));
        let r = outcome(&f, "zh", "en", "短句", mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
        assert_eq!((r.origin, r.pack_missing), (Origin::AiUnverified, true));
        // 英翻繁中照舊：Apple AI＋比對
        let f = fake(OK, OK);
        let r = outcome(&f, "en", "zh-TW", "hello", mt_failed(ProviderError::Network("x".into()))).ok().unwrap();
        assert_eq!(r.origin, Origin::Ai);
        assert!(f.engines().contains(&Engine::AppleFm));
    }

    #[test]
    fn cloud_first_fallback_reports_progress_only_when_local_engines_run() {
        let progress = |f: &Fake, src: &str, tgt: &str, text: &str, error: ProviderError| {
            let seen = std::cell::RefCell::new(None);
            let _ = cloud_first_outcome(f, src, tgt, text, mt_failed(error), |m| *seen.borrow_mut() = Some(m));
            seen.into_inner()
        };
        // 退回本機：載入中先顯示退回狀態，用詞與結果下方的提示同一套
        let f = fake(OK, OK);
        assert_eq!(progress(&f, "en", "zh-TW", "hello", ProviderError::Network("x".into())).as_deref(), Some("連不上 Google，改用本機翻譯中…"));
        let f = fake(OK, OK);
        assert_eq!(progress(&f, "en", "zh-TW", "hello", api_err(403, "x")).as_deref(), Some("Google API key 無效，改用本機翻譯中…"));
        // MT 成功、同語言、超過本機長文上限：不跑本機，不顯示
        let f = fake(OK, OK);
        let mut called = false;
        let _ = cloud_first_outcome(&f, "en", "zh-TW", "hello", Ok(mt_ok()), |_| called = true);
        assert!(!called);
        let f = fake(OK, OK);
        assert_eq!(progress(&f, "zh", "zh-TW", "今天開會", ProviderError::Network("x".into())), None);
        let f = fake(OK, OK);
        assert_eq!(progress(&f, "zh", "en", &zh_long(), ProviderError::Network("x".into())), None);
    }

    #[test]
    fn cloud_first_same_language_mt_failure_says_no_translation_needed() {
        let f = fake(OK, OK);
        let e = outcome(&f, "zh", "zh-TW", "今天開會", mt_failed(ProviderError::Network("x".into()))).err().unwrap();
        assert_eq!(e.user_message(providers::Surface::Glance), "原文已經是繁體中文，不需要翻譯");
        assert!(f.ran.lock().unwrap().is_empty());
        // 有 key 的雲端優先：同語言照 D14 先交給 MT（繁簡轉換等）
        assert!(same_language_error(EnginePref::CloudFirst, "zh", "zh-TW", true).is_none());
    }

    #[test]
    fn cloud_first_both_failing_reports_the_cloud_cause_first() {
        let f = fake((Err(ProviderError::Unavailable("apple_intelligence_off")), Ok("x")), (Err(ProviderError::NotInstalled), Ok("x")));
        let e = outcome(&f, "en", "zh-TW", "hello", mt_failed(api_err(401, "x"))).err().unwrap();
        assert_eq!(e.engine, Engine::Mt(Provider::Google));
        let m = e.user_message(providers::Surface::Glance);
        assert!(m.starts_with("Google API key 無效 — 請到設定檢查；本機也無法翻譯："), "{m}");
        assert!(m.contains("語言包"), "{m}");
    }

    #[test]
    fn cloud_first_long_text_goes_straight_to_mt() {
        // 有網路時長文直接 MT，不受本機 500 字上限（仍受 2,000 字截斷，在過濾層）
        let n = LOCAL_MAX_CJK_TO_LATIN + 1;
        assert_eq!(length_route(EnginePref::CloudFirst, "zh", "en", n, true), LengthRoute::Normal);
    }

    #[test]
    fn local_only_never_sends_mt() {
        assert_eq!(effective_pref(EngineOrder::LocalOnly, true), EnginePref::LocalOnly);
        // 長文、同語言：有 key 也直接回提示（不送 MT）；預覽不送 MT
        assert_eq!(length_route(EnginePref::LocalOnly, "zh", "en", LOCAL_MAX_CJK_TO_LATIN + 1, true), LengthRoute::TooLong);
        assert!(same_language_error(EnginePref::LocalOnly, "zh", "zh-TW", true).is_some());
        assert_eq!(preview_next(&Preview::Unavailable(ProviderError::NotInstalled), EnginePref::LocalOnly, true), PreviewNext::NoPreview);
        assert_eq!(unverified_ai_fallback(EnginePref::LocalOnly, &no_reference_then_mt_failed(false, ProviderError::NotInstalled)), None);
        // 長文提示不叫人填 key
        let text = zh_long();
        let s = Settings::default();
        let client = reqwest::Client::new();
        let e = tauri::async_runtime::block_on(translate_routed(
            &s, EnginePref::LocalOnly, Provider::Google, Some("not-a-real-key"), &client, &text,
        ))
        .err()
        .unwrap();
        assert!(matches!(e.error, ProviderError::TooLongForLocal { local_only: true }));
        assert!(!e.user_message(providers::Surface::Glance).contains("API Key"));
    }

    #[test]
    fn secrets_are_never_sent_to_mt_even_in_cloud_first() {
        // 縱深防禦：就算有入口漏了過濾，路由層唯一的 MT 入口也不送（測試用明顯假造的 key 樣式）
        let client = reqwest::Client::new();
        for secret in ["AIzaFAKEFAKEFAKEFAKEFAKEFAKEFAKE000", "sk-FAKE-not-a-real-key-000"] {
            let r = tauri::async_runtime::block_on(try_mt(
                Provider::Google, Some("not-a-real-key"), &client, secret, "en", "zh-TW",
            ));
            let a = r.err().expect("blocked");
            assert!(!a.ran, "沒有送出");
            assert!(matches!(a.error, ProviderError::Unavailable("secret")));
        }
    }
}
