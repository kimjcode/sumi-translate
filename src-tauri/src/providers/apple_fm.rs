//! Apple 裝置端語言模型 provider（D14 第一層；macOS 26+、M1+、已開 Apple Intelligence）。
//! 本機推論，文字不離開 Mac。
//!
//! 紅線：
//! - 翻譯剪貼簿文字的模型 session 永遠不給工具（Swift 端 `fmSession` 不帶 tools）；輸出只當純文字。
//! - 不 log 原文或譯文。

use std::sync::atomic::{AtomicU64, Ordering};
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
    // 決策 F：繁中後處理（Big5 閘門＋台灣詞彙表）。
    let out = if target == "zh-TW" { super::zh_tw::to_taiwan(&out) } else { out };
    if looks_untranslated(text, &out, base(target)) {
        return Err(ProviderError::Untranslated);
    }
    Ok(Translation {
        text: out,
        detected_source: Some(src.to_string()),
    })
}

/// 預熱最短間隔：每次複製都會按 ⌘C，10 秒內最多預熱一次（計畫 1.6）。
const PREWARM_GAP_MS: u64 = 10_000;
static LAST_PREWARM_MS: AtomicU64 = AtomicU64::new(0);

/// 間隔閘門（純邏輯，可單測）：距上次放行超過 `gap_ms` 才放行並記下這次。
fn prewarm_gate(last: &AtomicU64, now_ms: u64, gap_ms: u64) -> bool {
    let prev = last.load(Ordering::Relaxed);
    if prev != 0 && now_ms.saturating_sub(prev) < gap_ms {
        return false;
    }
    last.compare_exchange(prev, now_ms.max(1), Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// 第一下 ⌘C 時呼叫：裝置端模型可用就預熱「翻成 `tgt`」的 session（非同步，不阻塞 event tap）。
/// Swift 端一定帶與實際提示一致的 promptPrefix（issues #22）。
pub fn prewarm_maybe(tgt: &str) {
    let Some(target) = fm_target(tgt) else { return };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if !prewarm_gate(&LAST_PREWARM_MS, now_ms, PREWARM_GAP_MS) {
        return;
    }
    std::thread::spawn(move || {
        if ready().is_ok() {
            apple_ffi::fm_prewarm(target);
            log::info!("apple-fm prewarm requested ({target})");
        }
    });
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
    fn prewarm_at_most_once_per_gap() {
        let last = AtomicU64::new(0);
        assert!(prewarm_gate(&last, 100_000, 10_000), "第一次放行");
        assert!(!prewarm_gate(&last, 105_000, 10_000), "10 秒內擋下");
        assert!(!prewarm_gate(&last, 109_999, 10_000));
        assert!(prewarm_gate(&last, 110_000, 10_000), "滿 10 秒再放行");
        assert!(!prewarm_gate(&last, 110_001, 10_000));
    }

    #[test]
    fn prewarm_skips_targets_the_model_does_not_handle() {
        // 不會 panic、不會動到閘門（目標不支援時直接返回）
        prewarm_maybe("ja");
        assert_eq!(LAST_PREWARM_MS.load(Ordering::Relaxed), 0);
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

    /// issues #22 回歸：預熱過的 session 翻韓文段落不可照抄原文。`cargo test --lib -- --ignored live_`
    #[test]
    #[ignore]
    fn live_prewarmed_session_still_translates() {
        ready().expect("on-device model not available on this Mac");
        let ko = "오늘 회의는 오후 세 시로 연기되었습니다. 자료는 회의 전에 공유 폴더에 올려 주세요.";
        for _ in 0..3 {
            apple_ffi::fm_prewarm("zh-TW");
            std::thread::sleep(Duration::from_millis(300));
            let r = translate_blocking("ko", "zh-TW", ko, Duration::from_secs(15)).expect("fm ko->zh failed");
            assert!(!looks_untranslated(ko, &r.text, "zh"));
        }
    }
}
