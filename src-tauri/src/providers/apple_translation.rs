//! Apple Translation provider（D14 第二層；macOS 26.4+、語言包已安裝）。
//! 本機翻譯，文字不離開 Mac。session 依語言對快取在 Swift 端。
//! 紅線：不 log 原文或譯文。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use super::apple_ffi::Strategy;
use super::apple_ffi::{self, BridgeError, PackStatus};
use super::{ProviderError, Translation};

pub const NAME: &str = "Apple 翻譯";

/// Sumi 語言碼 → Apple Translation 的語言碼。中文要指定字形，其餘取基底語言。
pub fn apple_code(lang: &str) -> String {
    let l = lang.to_lowercase();
    match l.as_str() {
        "zh-cn" | "zh-sg" | "zh-hans" => "zh-Hans".into(),
        _ if l == "zh" || l.starts_with("zh-") => "zh-Hant".into(),
        _ => l.split(['-', '_']).next().unwrap_or(&l).to_string(),
    }
}

/// 這台機器能不能用 Apple Translation 翻這個語言對（系統版本＋語言包已下載）。
/// 會同步查語言包狀態（Swift 端最多 2 秒），不可在主執行緒呼叫。
pub fn ready(src: &str, tgt: &str) -> Result<(), ProviderError> {
    if !apple_ffi::translation_supported() {
        return Err(ProviderError::Unsupported);
    }
    match apple_ffi::pack_status(&apple_code(src), &apple_code(tgt)) {
        PackStatus::Installed => Ok(()),
        PackStatus::NotDownloaded => Err(ProviderError::NotInstalled),
        PackStatus::Unsupported | PackStatus::OsTooOld => Err(ProviderError::Unsupported),
    }
}

/// 翻譯（阻塞，最多等 `limit`）。`src` 必須是本機判斷出的來源語言（Apple Translation 不自動偵測）。
/// 給使用者看的用 `HighFidelity`；注入防線的比對參照用 `LowLatency`（計畫 1.5，3b）。
pub fn translate_blocking(
    src: &str,
    tgt: &str,
    text: &str,
    strategy: Strategy,
    limit: Duration,
) -> Result<Translation, ProviderError> {
    if !apple_ffi::translation_supported() {
        return Err(ProviderError::Unsupported);
    }
    let target = apple_code(tgt);
    let out = apple_ffi::translate(&apple_code(src), &target, text, strategy, limit)
        .map_err(from_bridge)?;
    // 決策 F：繁中後處理（Big5 閘門＋台灣詞彙表）。
    let out = if target == "zh-Hant" { super::zh_tw::to_taiwan(&out) } else { out };
    Ok(Translation {
        text: out,
        detected_source: Some(src.to_string()),
    })
}

/// 「這個語言對的 lowLatency 會失敗」的記憶體快取（例如這台 Mac 的法文→繁中幾毫秒內就回錯誤）。
/// 記下後同一語言對直接用 highFidelity 當參照，不重複失敗。
/// 標記 5 分鐘後過期（issues #32）：離線時的 not_installed 等暫時性錯誤不能記到 App 重開；
/// 真的不支援的語言對過期後只多試一次（失敗約 5 ms）。
pub const LOW_LATENCY_UNSUPPORTED_TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct LowLatencyUnsupported(Mutex<HashMap<String, Instant>>);

impl LowLatencyUnsupported {
    fn key(src: &str, tgt: &str) -> String {
        format!("{}>{}", apple_code(src), apple_code(tgt))
    }
    pub fn contains(&self, src: &str, tgt: &str) -> bool {
        self.expires_in(src, tgt).is_some()
    }
    /// 還在標記中時回剩餘時間；沒標記或已過期回 None。
    pub fn expires_in(&self, src: &str, tgt: &str) -> Option<Duration> {
        self.expires_in_at(src, tgt, Instant::now())
    }
    pub fn insert(&self, src: &str, tgt: &str) {
        self.insert_at(src, tgt, Instant::now());
    }
    fn expires_in_at(&self, src: &str, tgt: &str, now: Instant) -> Option<Duration> {
        let map = self.0.lock().expect("ll cache poisoned");
        let expiry = *map.get(&Self::key(src, tgt))?;
        (expiry > now).then(|| expiry - now)
    }
    fn insert_at(&self, src: &str, tgt: &str, now: Instant) {
        self.0
            .lock()
            .expect("ll cache poisoned")
            .insert(Self::key(src, tgt), now + LOW_LATENCY_UNSUPPORTED_TTL);
    }
}

/// 全 App 共用的那一份。
pub fn low_latency_unsupported() -> &'static LowLatencyUnsupported {
    static C: OnceLock<LowLatencyUnsupported> = OnceLock::new();
    C.get_or_init(LowLatencyUnsupported::default)
}

/// 橋接錯誤 → provider 錯誤（兩個 Apple provider 共用）。
pub(crate) fn from_bridge(e: BridgeError) -> ProviderError {
    match e {
        BridgeError::NotInstalled => ProviderError::NotInstalled,
        BridgeError::Unsupported | BridgeError::UnsupportedLanguage | BridgeError::OsTooOld => {
            ProviderError::Unsupported
        }
        BridgeError::Timeout => ProviderError::Timeout,
        // 限速、安全過濾（限速時也可能報成這個）、忙碌：都當「這次不可用」，直接換下一層，不重試。
        BridgeError::ModelUnavailable
        | BridgeError::RateLimited
        | BridgeError::Guardrail
        | BridgeError::ContextExceeded
        | BridgeError::Busy
        | BridgeError::Other => ProviderError::Unavailable(e.code()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_codes() {
        assert_eq!(apple_code("zh-TW"), "zh-Hant");
        assert_eq!(apple_code("zh"), "zh-Hant");
        assert_eq!(apple_code("zh-HK"), "zh-Hant");
        assert_eq!(apple_code("zh-Hant"), "zh-Hant");
        assert_eq!(apple_code("zh-CN"), "zh-Hans");
        assert_eq!(apple_code("en"), "en");
        assert_eq!(apple_code("EN-US"), "en");
        assert_eq!(apple_code("ja"), "ja");
    }

    #[test]
    fn low_latency_cache_is_per_language_pair() {
        let c = LowLatencyUnsupported::default();
        assert!(!c.contains("fr", "zh-TW"));
        c.insert("fr", "zh-TW");
        assert!(c.contains("fr", "zh-TW"));
        assert!(c.contains("fr", "zh"), "同一個 Apple 語言碼（zh-Hant）視為同一語言對");
        assert!(!c.contains("ja", "zh-TW"));
        assert!(!c.contains("zh", "fr"), "方向不同是不同語言對");
    }

    #[test]
    fn low_latency_mark_expires_after_ttl() {
        let c = LowLatencyUnsupported::default();
        let t0 = Instant::now();
        c.insert_at("en", "zh-TW", t0);
        let just_before = t0 + LOW_LATENCY_UNSUPPORTED_TTL - Duration::from_secs(1);
        assert_eq!(c.expires_in_at("en", "zh-TW", just_before), Some(Duration::from_secs(1)));
        assert_eq!(c.expires_in_at("en", "zh-TW", t0 + LOW_LATENCY_UNSUPPORTED_TTL), None, "滿 5 分鐘就過期");
        // 過期後再失敗：重新記 5 分鐘。
        let later = t0 + LOW_LATENCY_UNSUPPORTED_TTL * 2;
        c.insert_at("en", "zh-TW", later);
        assert_eq!(c.expires_in_at("en", "zh-TW", later), Some(LOW_LATENCY_UNSUPPORTED_TTL));
    }

    #[test]
    fn bridge_errors_map() {
        assert!(matches!(from_bridge(BridgeError::NotInstalled), ProviderError::NotInstalled));
        assert!(matches!(from_bridge(BridgeError::OsTooOld), ProviderError::Unsupported));
        assert!(matches!(from_bridge(BridgeError::UnsupportedLanguage), ProviderError::Unsupported));
        assert!(matches!(from_bridge(BridgeError::Timeout), ProviderError::Timeout));
        assert!(matches!(
            from_bridge(BridgeError::RateLimited),
            ProviderError::Unavailable("rate_limited")
        ));
    }

    // Apple Translation 沒有 cargo test 實機測試：它需要主執行緒在跑 run loop（spike Q1），
    // 測試程式沒有，查語言包會卡到逾時。實機驗證在打包好的 App 內做（計畫第五節手動整合）。
}
