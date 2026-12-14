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
    /// 中／日／韓 → 拉丁語系超過本機長文上限，又不能送 MT（沒有 key 或手動鎖定 Apple；issues #24）。
    TooLongForLocal,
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
            Surface::Workbench => "停頓後會自動重試，或按「AI 翻譯」",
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
            ProviderError::TooLongForLocal => format!(
                "超過本機長文上限（{} 字），請分段處理，或於設定填入 API Key 解鎖",
                crate::router::LOCAL_MAX_CJK_TO_LATIN
            ),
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
            ProviderError::TooLongForLocal => "too_long_local",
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

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .expect("failed to build HTTP client")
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

    #[test]
    fn retry_hint_depends_on_where_the_message_is_shown() {
        for e in [ProviderError::Timeout, ProviderError::Untranslated] {
            let g = e.user_message_named("Apple 翻譯", Surface::Glance);
            let w = e.user_message_named("Apple 翻譯", Surface::Workbench);
            assert!(g.contains("再按一次 ⌘C 重試"), "{g}");
            assert!(w.contains("停頓後會自動重試，或按「AI 翻譯」"), "{w}");
            assert!(!w.contains("⌘C"), "Workbench 不叫使用者按 ⌘C");
        }
        // 其他錯誤兩邊相同
        let m = ProviderError::MissingKey;
        assert_eq!(m.user_message_named("Google", Surface::Glance), m.user_message_named("Google", Surface::Workbench));
    }
}
