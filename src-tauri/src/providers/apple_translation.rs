//! Apple Translation provider（D14 第二層；macOS 26.4+、語言包已安裝）。
//! 本機翻譯，文字不離開 Mac。session 依語言對快取在 Swift 端。
//! 紅線：不 log 原文或譯文。

use std::time::Duration;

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
pub fn translate_blocking(
    src: &str,
    tgt: &str,
    text: &str,
    limit: Duration,
) -> Result<Translation, ProviderError> {
    if !apple_ffi::translation_supported() {
        return Err(ProviderError::Unsupported);
    }
    let out = apple_ffi::translate(&apple_code(src), &apple_code(tgt), text, limit)
        .map_err(from_bridge)?;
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

/// 橋接錯誤 → provider 錯誤（兩個 Apple provider 共用）。
pub(crate) fn from_bridge(e: BridgeError) -> ProviderError {
    match e {
        BridgeError::NotInstalled => ProviderError::NotInstalled,
        BridgeError::Unsupported | BridgeError::UnsupportedLanguage | BridgeError::OsTooOld => {
            ProviderError::Unsupported
        }
        BridgeError::Timeout => ProviderError::Timeout,
        BridgeError::ModelUnavailable
        | BridgeError::RateLimited
        | BridgeError::Guardrail
        | BridgeError::ContextExceeded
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
