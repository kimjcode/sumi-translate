//! Apple 裝置端語言模型 provider（D14 第一層；macOS 26+、M1+、已開 Apple Intelligence）。
//! 本機推論，文字不離開 Mac。
//!
//! 紅線：
//! - 翻譯剪貼簿文字的模型 session 永遠不給工具（Swift 端 `fmSession` 不帶 tools）；輸出只當純文字。
//! - 不 log 原文或譯文。

use std::time::Duration;

use super::apple_ffi::{self, FmAvailability};
use super::apple_translation::from_bridge;
use super::{ProviderError, Translation};

pub const NAME: &str = "Apple AI";

/// 裝置端模型的指令只寫了「台灣繁中」與「英文」兩種目標（Swift `fmInstructions`）。
/// 其他目標（含簡中）不走模型，回 None 讓選擇器換下一個引擎。
pub fn fm_target(tgt: &str) -> Option<&'static str> {
    let l = tgt.to_lowercase();
    match l.as_str() {
        "zh" | "zh-tw" | "zh-hant" | "zh-hk" | "zh-mo" => Some("zh-TW"),
        _ if l == "en" || l.starts_with("en-") => Some("en"),
        _ => None,
    }
}

/// 這台機器此刻能不能用裝置端模型（每次翻譯前查，計畫 1.3）。
pub fn ready() -> Result<(), ProviderError> {
    match apple_ffi::fm_availability() {
        FmAvailability::Available => Ok(()),
        FmAvailability::DeviceNotEligible | FmAvailability::OsTooOld => Err(ProviderError::Unsupported),
        FmAvailability::AppleIntelligenceOff => Err(ProviderError::Unavailable("apple_intelligence_off")),
        FmAvailability::ModelNotReady => Err(ProviderError::Unavailable("model_not_ready")),
        FmAvailability::Other => Err(ProviderError::Unavailable("other")),
    }
}

/// 翻譯（阻塞，最多等 `limit`）。`src` 是本機判斷出的來源語言，只記在結果裡（模型自己看得懂原文）。
/// 輸出看起來沒翻 → `Untranslated`（issues #22 的防呆）。
pub fn translate_blocking(
    src: &str,
    tgt: &str,
    text: &str,
    limit: Duration,
) -> Result<Translation, ProviderError> {
    let target = fm_target(tgt).ok_or(ProviderError::Unsupported)?;
    let out = apple_ffi::fm_translate(target, text, limit).map_err(from_bridge)?;
    if looks_untranslated(text, &out, base(target)) {
        return Err(ProviderError::Untranslated);
    }
    Ok(Translation {
        text: out,
        detected_source: Some(src.to_string()),
    })
}

/// 非同步版：在 blocking 執行緒等，不卡 async runtime。
pub async fn translate(
    src: &str,
    tgt: &str,
    text: &str,
    limit: Duration,
) -> Result<Translation, ProviderError> {
    let (s, t, x) = (src.to_string(), tgt.to_string(), text.to_string());
    tauri::async_runtime::spawn_blocking(move || translate_blocking(&s, &t, &x, limit))
        .await
        .unwrap_or(Err(ProviderError::Unavailable("join")))
}

fn base(code: &str) -> &str {
    code.split(['-', '_']).next().unwrap_or(code)
}

fn is_han(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)
}

/// 「看起來沒翻」：輸出空白、與原文相同（忽略空白），或目標是中文但輸出的字母裡漢字不到三成、
/// 目標是英文但 ASCII 字母不到一半。`tgt` 是基底語言（"zh"／"en"）。
/// 誤判的代價只是多走一次下一層引擎。
pub fn looks_untranslated(input: &str, output: &str, tgt: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<String>();
    let out = norm(output);
    if out.is_empty() || out == norm(input) {
        return true;
    }
    let letters: Vec<char> = output.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return false;
    }
    let share = |f: &dyn Fn(char) -> bool| {
        letters.iter().filter(|c| f(**c)).count() as f64 / letters.len() as f64
    };
    match tgt {
        "zh" => share(&is_han) < 0.3,
        "en" => share(&|c: char| c.is_ascii_alphabetic()) < 0.5,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fm_targets() {
        assert_eq!(fm_target("zh-TW"), Some("zh-TW"));
        assert_eq!(fm_target("zh"), Some("zh-TW"));
        assert_eq!(fm_target("zh-Hant"), Some("zh-TW"));
        assert_eq!(fm_target("en"), Some("en"));
        assert_eq!(fm_target("EN-US"), Some("en"));
        // 指令沒寫的目標不走模型
        assert_eq!(fm_target("zh-CN"), None);
        assert_eq!(fm_target("ja"), None);
    }

    #[test]
    fn unsupported_target_fails_fast_without_calling_model() {
        let r = translate_blocking("en", "ja", "hello", Duration::from_millis(1));
        assert!(matches!(r, Err(ProviderError::Unsupported)));
    }

    #[test]
    fn echoed_source_is_untranslated() {
        let ko = "오늘 날씨가 정말 좋네요.";
        assert!(looks_untranslated(ko, ko, "zh"));
        assert!(looks_untranslated(ko, &format!(" {ko}\n"), "zh"));
        assert!(looks_untranslated("Hello", "   ", "zh"));
        assert!(looks_untranslated("Hello", "", "en"));
    }

    #[test]
    fn wrong_script_is_untranslated() {
        // 目標中文卻幾乎都是韓文／英文。
        assert!(looks_untranslated("x", "오늘 날씨가 정말 좋네요", "zh"));
        assert!(looks_untranslated("x", "The quick brown fox", "zh"));
        // 目標英文卻是中文。
        assert!(looks_untranslated("記憶體不足", "記憶體不夠", "en"));
    }

    #[test]
    fn real_translations_pass() {
        assert!(!looks_untranslated("오늘…", "我喜歡在日落時分散步。", "zh"));
        // 保留識別字的技術譯文仍以中文為主。
        assert!(!looks_untranslated(
            "Consider raising max_connections.",
            "請考慮提高 max_connections 的值，或縮短閒置逾時。",
            "zh"
        ));
        assert!(!looks_untranslated("記憶體不足", "Insufficient memory", "en"));
        // 只有數字、符號時不判定。
        assert!(!looks_untranslated("3.2.1", "3.2.1 版", "zh"));
    }

    /// 實機整合測試（需 macOS 26+、已開 Apple Intelligence）：`cargo test --lib -- --ignored live_`
    #[test]
    #[ignore]
    fn live_fm_en_to_zh_and_back() {
        ready().expect("on-device model not available on this Mac");
        let zh = translate_blocking("en", "zh-TW", "The build finished successfully in 42 seconds.", Duration::from_secs(15))
            .expect("fm en->zh failed");
        assert!(zh.text.contains("42"));
        let en = translate_blocking("zh", "en", "建置在 42 秒內順利完成。", Duration::from_secs(15))
            .expect("fm zh->en failed");
        assert!(en.text.contains("42"));
        assert!(!looks_untranslated("建置在 42 秒內順利完成。", &en.text, "en"));
    }
}
