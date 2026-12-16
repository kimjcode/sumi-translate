//! 服務抽象層：MT / LLM(Gemini) / Dictionary 統一介面。
//! 外部 API 呼叫只能在這個模組（CLAUDE.md 邊界規則）。

pub mod apple_ffi;
pub mod apple_fm;
pub mod apple_translation;
pub mod dictionary;
pub mod fm_guard;
pub mod llm;
pub mod mt;
pub mod zh_tw;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Deepl,
}

impl Provider {
    pub fn display_name(&self) -> &'static str {
        match self {
            Provider::Google => "Google",
            Provider::Deepl => "DeepL",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Translation {
    pub text: String,
    /// provider 偵測到的來源語言碼（小寫，如 "en"）。
    pub detected_source: Option<String>,
}

#[derive(Debug)]
#[allow(dead_code)] // 內部欄位供 Debug 輸出與測試使用
pub enum ProviderError {
    MissingKey,
    Network(String),
    Api { status: u16, message: String },
    Parse(String),
    // ── Apple 本機引擎（D14）──
    /// Apple Translation 語言包還沒下載。
    NotInstalled,
    /// 系統版本、語言或語言對不支援。
    Unsupported,
    /// 引擎暫時不能用（Apple Intelligence 未開、模型未就緒、限速、安全過濾等）；附 log 用代號。
    Unavailable(&'static str),
    /// 超過等待上限。
    Timeout,
    /// 輸出看起來沒翻（照抄原文、換成原語言、空白）。
    Untranslated,
    /// 中／日／韓 → 拉丁語系超過本機長文上限，又不能送 MT（沒有 key 或僅限本機；issues #24）。
    /// `local_only`：設定為「僅限本機」，訊息不能叫人填 key（10.2.4）。
    TooLongForLocal { local_only: bool },
    /// 原文已經是目標語言、又不能送 MT（沒有 key 或手動鎖定 Apple；實機驗收 7.3）。附目標語言碼。
    SameLanguage(String),
}

/// 目標語言的中文名稱（使用者看的訊息用）。
pub fn lang_display_name(code: &str) -> String {
    let lower = code.to_lowercase();
    match lower.as_str() {
        "zh-cn" | "zh-sg" | "zh-hans" => "簡體中文".into(),
        l if l == "zh" || l.starts_with("zh-") => "繁體中文".into(),
        l => match l.split(['-', '_']).next().unwrap_or(l) {
            "en" => "英文".into(),
            "ja" => "日文".into(),
            "ko" => "韓文".into(),
            "fr" => "法文".into(),
            "de" => "德文".into(),
            "es" => "西班牙文".into(),
            _ => code.to_string(),
        },
    }
}

/// 錯誤訊息顯示在哪裡（外部審閱第 6 條）：重試方法不同——Glance 再按一次 ⌘C，Workbench 停頓後會自動重試。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Glance,
    Workbench,
}

impl Surface {
    fn retry_hint(self) -> &'static str {
        match self {
            Surface::Glance => "再按一次 ⌘C 重試",
            Surface::Workbench => "停頓後會自動重試，或按「重新翻譯」",
        }
    }
}

impl ProviderError {
    /// 給使用者看的訊息：說「怎麼了、怎麼解」（ui-spec 文案底線）。服務名稱由呼叫端帶入
    /// （MT 用 `Provider::display_name`，Apple 引擎與 Gemini 各用自己的名稱）。
    ///
    /// 友善化原則（缺口 B）：依**錯誤類型**轉成繁中訊息，講清楚「哪裡錯 + 怎麼辦」，
    /// 但**絕不露原始 API 錯誤字串、HTTP code、技術細節**。原始錯誤可能夾帶 URL / key，
    /// 一律不外漏到 UI（紅線）。
    pub fn user_message_named(&self, name: &str, surface: Surface) -> String {
        match self {
            ProviderError::MissingKey => {
                format!("尚未設定 {name} API key — 到 Sumi 設定視窗貼上即可")
            }
            // 連線類（斷網 / 逾時 / DNS）：原始字串可能含 URL，不外露。
            ProviderError::Network(_) => {
                format!("連不上 {name} — 請檢查網路後再試一次")
            }
            ProviderError::Api { status, message } => {
                if is_auth_error(*status, message) {
                    // 認證類（401/403，或 Google/Gemini 對無效 key 回的 400）→ 有明確解法：去設定。
                    format!("{name} API key 無效 — 請到設定檢查或重新貼上")
                } else if matches!(status, 429 | 503) {
                    // 忙碌類（額度 / 過載）。
                    format!("{name} 服務暫時忙碌 — 請稍後再試")
                } else {
                    // 其他未知：通用友善訊息，不露原始英文與 HTTP code。
                    format!("{name} 暫時無法使用 — 請稍後再試，持續發生請回報")
                }
            }
            ProviderError::Parse(_) => {
                format!("看不懂 {name} 的回應 — 請稍後再試，持續發生請回報")
            }
            ProviderError::NotInstalled => format!(
                "{name}的語言包還沒下載 — 到「系統設定 › 一般 › 語言與地區 › 翻譯語言」下載"
            ),
            ProviderError::Unsupported => format!("{name}不支援這個語言組合"),
            // 使用者能自己解的：Apple Intelligence 沒開、模型還沒下載完。
            ProviderError::Unavailable("apple_intelligence_off" | "model_not_ready") => format!(
                "{name}目前無法使用 — 請確認 Apple Intelligence 已開啟且模型已下載完成"
            ),
            // 其餘（限速、安全過濾、忙碌等）：不斷定原因——被限速時也可能報成安全過濾。
            ProviderError::Unavailable(_) => format!("{name}暫時無法使用 — 請稍後再試"),
            ProviderError::Timeout => format!("{name}回應逾時 — {}", surface.retry_hint()),
            ProviderError::Untranslated => format!("{name}沒有產生譯文 — {}", surface.retry_hint()),
            ProviderError::SameLanguage(tgt) => {
                format!("原文已經是{}，不需要翻譯", lang_display_name(tgt))
            }
            ProviderError::TooLongForLocal { local_only: false } => format!(
                "超過本機長文上限（{} 字），請分段處理，或於設定填入 API Key 解鎖",
                crate::router::LOCAL_MAX_CJK_TO_LATIN
            ),
            ProviderError::TooLongForLocal { local_only: true } => format!(
                "超過本機長文上限（{} 字），請分段處理（設定為「僅限本機」，不會送到雲端）",
                crate::router::LOCAL_MAX_CJK_TO_LATIN
            ),
        }
    }

    /// 雲端優先時 MT 失敗的原因與解法（Q3／Q4）：(原因, 解法)。原因點明是哪一種錯，使用者才知道 key 壞了或額度用完。
    /// 不露原始錯誤字串與 HTTP code（同 `user_message_named`）。
    fn cloud_cause(&self, name: &str) -> (String, &'static str) {
        match self {
            ProviderError::Network(_) => (format!("連不上 {name}"), "請檢查網路"),
            ProviderError::Api { status, message } if is_auth_error(*status, message) => {
                (format!("{name} API key 無效"), "請到設定檢查")
            }
            // 429：Google 額度／頻率上限；456：DeepL 額度用完。
            ProviderError::Api { status: 429 | 456, .. } => (format!("{name} 額度已用完或請求過多"), "請到設定檢查"),
            ProviderError::Api { status: 500..=599, .. } => (format!("{name} 服務暫時無法使用"), "請稍後再試"),
            _ => (format!("{name} 暫時無法使用"), "請稍後再試"),
        }
    }

    /// 雲端優先、MT 失敗後改用本機翻譯成功時，譯文下方的小字（Q3）。key 無效／額度用完要點明並請使用者到設定檢查（Q4）。
    pub fn cloud_fallback_notice(&self, name: &str) -> String {
        let (cause, action) = self.cloud_cause(name);
        if action == "請到設定檢查" {
            format!("{cause}，已改用本機翻譯 — {action}")
        } else {
            format!("{cause}，已改用本機翻譯")
        }
    }

    /// 雲端優先、MT 失敗、本機翻譯還在跑時，Glance 載入中的狀態文字（Kim 2026-12-16，review-bridge 20）。
    /// 原因分類與用詞沿用 `cloud_fallback_notice`，結果出來後改顯示那句。
    pub fn cloud_fallback_progress(&self, name: &str) -> String {
        format!("{}，改用本機翻譯中…", self.cloud_cause(name).0)
    }

    /// 雲端優先、MT（self）失敗、退回本機也失敗時的訊息：以雲端原因為主，本機原因接在後面（10.2.3）。
    /// 本機是因為長文上限不翻（#24）時合併成一句，例如「連不上 Google，本機一次最多翻 500 字 — 請檢查網路或分段處理」。
    pub fn cloud_then_local_message(&self, name: &str, local: &ProviderError, local_message: &str) -> String {
        let (cause, action) = self.cloud_cause(name);
        match local {
            ProviderError::TooLongForLocal { .. } => format!(
                "{cause}，本機一次最多翻 {} 字 — {action}或分段處理",
                crate::router::LOCAL_MAX_CJK_TO_LATIN
            ),
            _ => format!("{cause} — {action}；本機也無法翻譯：{local_message}"),
        }
    }

    /// log 用的短代號：不含原始錯誤字串（可能夾帶 URL）、也不含任何內容。
    pub fn log_code(&self) -> &'static str {
        match self {
            ProviderError::MissingKey => "missing_key",
            ProviderError::Network(_) => "network",
            ProviderError::Api { .. } => "api",
            ProviderError::Parse(_) => "parse",
            ProviderError::NotInstalled => "not_installed",
            ProviderError::Unsupported => "unsupported",
            ProviderError::Unavailable(code) => code,
            ProviderError::Timeout => "timeout",
            ProviderError::Untranslated => "untranslated",
            ProviderError::TooLongForLocal { .. } => "too_long_local",
            ProviderError::SameLanguage(_) => "same_language",
        }
    }
}

/// 是否為「API key 無效 / 認證失敗」類錯誤。
///
/// 涵蓋 401/403，以及 Google Translation v2 與 Gemini 對**無效 key** 回的 HTTP 400
/// （body 帶 `API key not valid. Please pass a valid API key.`）。判斷只看狀態碼與
/// 錯誤型別字串，**不含、也不回傳 key**。
fn is_auth_error(status: u16, message: &str) -> bool {
    if matches!(status, 401 | 403) {
        return true;
    }
    if status == 400 {
        let m = message.to_ascii_lowercase();
        return m.contains("api key not valid")
            || m.contains("api_key_invalid")
            || m.contains("invalid api key")
            || m.contains("api key is invalid");
    }
    false
}

/// MT provider 統一 trait。新 provider 實作此 trait 後加進 `translate` 的分派即可。
pub trait MtTranslator {
    #[allow(dead_code)] // trait 契約的一部分，分派目前走 enum
    fn provider(&self) -> Provider;

    async fn translate(
        &self,
        client: &reqwest::Client,
        api_key: &str,
        text: &str,
        target_lang: &str,
    ) -> Result<Translation, ProviderError>;
}

/// 依設定分派到對應 adapter（async trait 不可做 trait object，以 enum 分派）。
pub async fn translate(
    provider: Provider,
    client: &reqwest::Client,
    api_key: &str,
    text: &str,
    target_lang: &str,
) -> Result<Translation, ProviderError> {
    match provider {
        Provider::Google => {
            mt::GoogleTranslator
                .translate(client, api_key, text, target_lang)
                .await
        }
        Provider::Deepl => {
            mt::DeepLTranslator
                .translate(client, api_key, text, target_lang)
                .await
        }
    }
}

/// MT 連線階段的等待上限：本機優先 5 秒；雲端優先 3 秒（Kim 2026-12-14 Q6：弱網或假連線時早點退回本機）。
pub fn mt_connect_timeout(cloud_first: bool) -> std::time::Duration {
    std::time::Duration::from_secs(if cloud_first { 3 } else { 5 })
}

/// MT 整個請求的等待上限：本機優先 10 秒；雲端優先 3 秒（Kim 2026-12-16：#31 ① 由 10 降到 5 秒，#33 再降到 3 秒）。
/// 斷網前建立的連線會被沿用、沒有連線階段可逾時，只能靠這個上限早點退回本機。
/// 雲端優先時連線上限（3 秒）等於整體上限，實際由整體上限決定。
pub fn mt_request_timeout(cloud_first: bool) -> std::time::Duration {
    std::time::Duration::from_secs(if cloud_first { 3 } else { 10 })
}

fn http_client_for(cloud_first: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(mt_connect_timeout(cloud_first))
        .timeout(mt_request_timeout(cloud_first))
        .build()
        .expect("failed to build HTTP client")
}

pub fn http_client() -> reqwest::Client {
    http_client_for(false)
}

/// 雲端優先送 MT 用的 client（連線上限 3 秒、整個請求 3 秒，見 `mt_connect_timeout`／`mt_request_timeout`）。
pub fn http_client_cloud_first() -> reqwest::Client {
    http_client_for(true)
}

/// 遮掉錯誤字串中可能夾帶的 API key（紅線縱深防禦）。
///
/// reqwest 連線層錯誤的 `Display` 會帶上完整請求 URL；若 key 放在 query string
/// （`?key=AIza…`），這個字串一旦進 log 就洩漏整把金鑰。Google MT 的 key 已改放 header
/// （URL 不再含 key），此函式是「未來任何拿 reqwest error 字串去 log」的根因防線：
/// 在 `ProviderError::Network` 建構時就把 `key=<value>` 一律遮成 `key=REDACTED`。
pub fn redact_secrets(input: &str) -> String {
    // ASCII 小寫化後做大小寫無關搜尋；位元組長度不變，索引與原字串對齊。
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;
    while idx < input.len() {
        match lower[idx..].find("key=") {
            Some(rel) => {
                let val_start = idx + rel + 4; // 跳過 "key="
                out.push_str(&input[idx..val_start]);
                // 吃掉 value：URL-safe key 字元（英數與 - _ . ~）。
                let mut end = val_start;
                for (off, c) in input[val_start..].char_indices() {
                    if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
                        end = val_start + off + c.len_utf8();
                    } else {
                        break;
                    }
                }
                if end > val_start {
                    out.push_str("REDACTED");
                }
                idx = end;
            }
            None => {
                out.push_str(&input[idx..]);
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_errors_have_actionable_chinese_messages() {
        let name = "Apple 翻譯";
        let all = [
            ProviderError::NotInstalled,
            ProviderError::Unsupported,
            ProviderError::Unavailable("rate_limited"),
            ProviderError::Timeout,
            ProviderError::Untranslated,
        ];
        for e in all {
            let m = e.user_message_named(name, Surface::Glance);
            assert!(m.starts_with(name), "{m}");
            // 不露內部代號或英文錯誤
            assert!(!m.contains("rate_limited") && !m.contains('_'), "{m}");
        }
        assert!(ProviderError::NotInstalled.user_message_named(name, Surface::Glance).contains("系統設定"));
        assert!(ProviderError::Timeout.user_message_named(name, Surface::Glance).contains("⌘C"));
        assert_eq!(ProviderError::Unavailable("guardrail").log_code(), "guardrail");
        // 限速／安全過濾不斷定是內容被擋，也不叫使用者去開 Apple Intelligence
        for code in ["guardrail_or_rate_limited", "rate_limited", "busy"] {
            let m = ProviderError::Unavailable(code).user_message_named(name, Surface::Glance);
            assert!(m.contains("稍後再試") && !m.contains("Apple Intelligence") && !m.contains("內容"), "{m}");
        }
        assert!(ProviderError::Unavailable("apple_intelligence_off").user_message_named(name, Surface::Glance).contains("Apple Intelligence"));
    }

    #[test]
    fn redacts_key_in_reqwest_url_error() {
        let err = "error sending request for url (https://translation.googleapis.com/language/translate/v2?key=AIzaSyD-9tSrke72PouQMnMX-a7eZSW0jkFMBWY)";
        let redacted = redact_secrets(err);
        assert!(!redacted.contains("AIzaSyD"), "key must not survive: {redacted}");
        assert!(redacted.contains("key=REDACTED"));
        assert!(redacted.contains("translate/v2")); // 其餘 URL 保留供診斷
    }

    #[test]
    fn redacts_multiple_and_is_case_insensitive() {
        let s = redact_secrets("a?Key=abc123&b=2&key=xyz_789");
        assert!(!s.contains("abc123") && !s.contains("xyz_789"));
        assert_eq!(s, "a?Key=REDACTED&b=2&key=REDACTED");
    }

    #[test]
    fn leaves_key_free_strings_untouched() {
        let s = "connection timed out after 10s";
        assert_eq!(redact_secrets(s), s);
        // 「key=」後面沒有值（空字串）不亂插 REDACTED。
        assert_eq!(redact_secrets("key="), "key=");
    }

    // ── 友善錯誤訊息（缺口 B）──────────────────────────────────────────────

    fn api(status: u16, message: &str) -> ProviderError {
        ProviderError::Api { status, message: message.into() }
    }

    #[test]
    fn invalid_key_400_maps_to_auth_message_not_raw() {
        // Google / Gemini 對無效 key 回 HTTP 400 + 「API key not valid」。
        let raw = "API key not valid. Please pass a valid API key.";
        let msg = api(400, raw).user_message_named("Google", Surface::Glance);
        assert!(msg.contains("API key 無效"), "should be friendly auth msg: {msg}");
        // 不可露原始英文與 HTTP code。
        assert!(!msg.contains("HTTP"));
        assert!(!msg.contains("400"));
        assert!(!msg.contains("not valid"));
    }

    #[test]
    fn auth_errors_401_403_map_to_auth_message() {
        for status in [401u16, 403] {
            let msg = api(status, "Authorization failed").user_message_named("DeepL", Surface::Glance);
            assert!(msg.contains("API key 無效"), "status {status}: {msg}");
            assert!(!msg.contains("Authorization"));
        }
    }

    #[test]
    fn busy_429_503_map_to_busy_message() {
        for status in [429u16, 503] {
            let msg = api(status, "Service Unavailable").user_message_named("Google", Surface::Glance);
            assert!(msg.contains("忙碌"), "status {status}: {msg}");
            assert!(!msg.contains("503") && !msg.contains("Unavailable"));
        }
    }

    #[test]
    fn unknown_api_error_hides_raw_message_and_code() {
        // 非認證、非忙碌的 400（例如 Invalid Value）→ 通用友善訊息，不露原文/HTTP code。
        let msg = api(400, "Invalid Value").user_message_named("Google", Surface::Glance);
        assert!(!msg.contains("400") && !msg.contains("Invalid Value"), "{msg}");
        assert!(msg.contains("暫時無法使用"));

        let msg404 = api(404, "models/foo is not found").user_message_named("Gemini", Surface::Glance);
        assert!(!msg404.contains("404") && !msg404.contains("not found"), "{msg404}");
    }

    #[test]
    fn network_and_missing_key_never_leak_raw() {
        // Network 原始字串可能含 redact 後的 URL，但友善訊息根本不帶它。
        let net = ProviderError::Network("error sending request for url (https://… key=REDACTED)".into())
            .user_message_named("Gemini", Surface::Glance);
        assert!(!net.contains("http") && !net.contains("url"), "{net}");
        assert!(net.contains("檢查網路"));

        let miss = ProviderError::MissingKey.user_message_named("Google", Surface::Glance);
        assert!(miss.contains("尚未設定"));
    }

    #[test]
    fn is_auth_error_classifies_status_and_message() {
        assert!(is_auth_error(401, ""));
        assert!(is_auth_error(403, ""));
        assert!(is_auth_error(400, "API key not valid. Please pass a valid API key."));
        // 400 但非 key 問題 → 不算認證。
        assert!(!is_auth_error(400, "Invalid Value"));
        assert!(!is_auth_error(429, "rate limit"));
    }

    // ── 雲端優先：MT 失敗退回本機（Kim 2026-12-14 Q3／Q4）──────────────────────

    #[test]
    fn cloud_fallback_notice_names_the_cause() {
        let offline = ProviderError::Network("offline".into());
        assert_eq!(offline.cloud_fallback_notice("Google"), "連不上 Google，已改用本機翻譯");
        // key 無效（含 Google 對無效 key 回的 400）、額度用完：點明原因＋請到設定檢查
        for e in [api(401, "x"), api(403, "x"), api(400, "API key not valid. Please pass a valid API key.")] {
            assert_eq!(e.cloud_fallback_notice("Google"), "Google API key 無效，已改用本機翻譯 — 請到設定檢查");
        }
        for e in [api(429, "Quota exceeded"), api(456, "Quota exceeded")] {
            let m = e.cloud_fallback_notice("DeepL");
            assert_eq!(m, "DeepL 額度已用完或請求過多，已改用本機翻譯 — 請到設定檢查");
        }
        // 服務端 5xx、其他：不叫人去設定
        assert_eq!(api(503, "x").cloud_fallback_notice("Google"), "Google 服務暫時無法使用，已改用本機翻譯");
        assert_eq!(api(400, "Invalid Value").cloud_fallback_notice("Google"), "Google 暫時無法使用，已改用本機翻譯");
        assert_eq!(ProviderError::Parse("x".into()).cloud_fallback_notice("Google"), "Google 暫時無法使用，已改用本機翻譯");
        // 不露原始錯誤與 HTTP code
        let m = api(400, "Invalid Value").cloud_fallback_notice("Google");
        assert!(!m.contains("400") && !m.contains("Invalid"));
    }

    #[test]
    fn cloud_fallback_progress_uses_the_same_causes() {
        assert_eq!(ProviderError::Network("offline".into()).cloud_fallback_progress("Google"), "連不上 Google，改用本機翻譯中…");
        assert_eq!(api(401, "x").cloud_fallback_progress("Google"), "Google API key 無效，改用本機翻譯中…");
        assert_eq!(api(503, "x").cloud_fallback_progress("Google"), "Google 服務暫時無法使用，改用本機翻譯中…");
        let m = api(400, "Invalid Value").cloud_fallback_progress("Google");
        assert_eq!(m, "Google 暫時無法使用，改用本機翻譯中…");
        assert!(!m.contains("400") && !m.contains("Invalid"));
    }

    #[test]
    fn cloud_then_local_message_puts_cloud_first() {
        let offline = ProviderError::Network("offline".into());
        let too_long = ProviderError::TooLongForLocal { local_only: false };
        assert_eq!(
            offline.cloud_then_local_message("Google", &too_long, "ignored"),
            "連不上 Google，本機一次最多翻 500 字 — 請檢查網路或分段處理"
        );
        let m = api(401, "x").cloud_then_local_message("Google", &too_long, "ignored");
        assert_eq!(m, "Google API key 無效，本機一次最多翻 500 字 — 請到設定檢查或分段處理");
        assert!(!m.contains("填入 API Key"), "有 key 時不可叫人填 key");
        let local = ProviderError::NotInstalled;
        let local_msg = local.user_message_named("Apple 翻譯", Surface::Glance);
        let m = offline.cloud_then_local_message("Google", &local, &local_msg);
        assert!(m.starts_with("連不上 Google — 請檢查網路；本機也無法翻譯："), "{m}");
        assert!(m.contains("語言包"), "{m}");
    }

    #[test]
    fn too_long_message_depends_on_why_cloud_is_not_used() {
        let no_key = ProviderError::TooLongForLocal { local_only: false }.user_message_named("Apple 翻譯", Surface::Glance);
        assert!(no_key.contains("填入 API Key"), "{no_key}");
        let local_only = ProviderError::TooLongForLocal { local_only: true }.user_message_named("Apple 翻譯", Surface::Glance);
        assert!(!local_only.contains("API Key") && local_only.contains("僅限本機"), "{local_only}");
    }

    #[test]
    fn cloud_first_gives_up_on_mt_sooner() {
        assert_eq!(mt_connect_timeout(true), std::time::Duration::from_secs(3));
        assert_eq!(mt_connect_timeout(false), std::time::Duration::from_secs(5));
        assert_eq!(mt_request_timeout(true), std::time::Duration::from_secs(3));
        assert!(mt_connect_timeout(true) <= mt_request_timeout(true), "連線上限不可超過整體上限");
        assert_eq!(mt_request_timeout(false), std::time::Duration::from_secs(10));
    }

    #[test]
    fn retry_hint_depends_on_where_the_message_is_shown() {
        for e in [ProviderError::Timeout, ProviderError::Untranslated] {
            let g = e.user_message_named("Apple 翻譯", Surface::Glance);
            let w = e.user_message_named("Apple 翻譯", Surface::Workbench);
            assert!(g.contains("再按一次 ⌘C 重試"), "{g}");
            assert!(w.contains("停頓後會自動重試，或按「重新翻譯」"), "{w}");
            assert!(!w.contains("⌘C"), "Workbench 不叫使用者按 ⌘C");
        }
        // 其他錯誤兩邊相同
        let m = ProviderError::MissingKey;
        assert_eq!(m.user_message_named("Google", Surface::Glance), m.user_message_named("Google", Surface::Workbench));
    }
}
