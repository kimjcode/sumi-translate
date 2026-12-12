//! Apple 本機引擎的 Rust FFI 封裝（Swift 端：`swift/AppleBridge.swift`，由 build.rs 編成 static lib）。
//! 這裡只做安全包裝與「有上限的等待」；引擎邏輯在 `apple_translation.rs`、`apple_fm.rs`。
//!
//! 紅線：此模組不 log 任何原文或譯文。錯誤只帶代號，不帶內容。
//! 執行緒：等待用 `recv_timeout`，**不可在主執行緒呼叫**（Apple Translation 在主執行緒同步等會死鎖）。

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

type Callback = extern "C" fn(*mut c_void, i32, *const c_char);

extern "C" {
    fn sumi_apple_translation_supported() -> i32;
    fn sumi_apple_status(src: *const c_char, tgt: *const c_char) -> i32;
    fn sumi_apple_translate(
        src: *const c_char,
        tgt: *const c_char,
        text: *const c_char,
        strategy: i32,
        ctx: *mut c_void,
        cb: Callback,
    );
    fn sumi_apple_hans_to_hant_gated(text: *const c_char) -> *mut c_char;
    fn sumi_apple_detect_language(text: *const c_char) -> *mut c_char;
    fn sumi_apple_free(p: *mut c_char);
    fn sumi_fm_availability() -> i32;
    fn sumi_fm_translate(tgt: *const c_char, text: *const c_char, ctx: *mut c_void, cb: Callback);
    fn sumi_fm_prewarm(tgt: *const c_char);
}

/// 橋接回報的失敗原因（只有代號，不含原文或譯文）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeError {
    /// Apple Translation 語言包未下載。
    NotInstalled,
    /// 語言對不支援。
    Unsupported,
    /// 系統或建置時的 SDK 太舊。
    OsTooOld,
    /// 裝置端模型未就緒／資產不可用。
    ModelUnavailable,
    RateLimited,
    /// 裝置端模型的安全過濾擋下或拒答。
    Guardrail,
    /// 超過裝置端模型的 context 長度。
    ContextExceeded,
    /// 裝置端模型不支援此語言。
    UnsupportedLanguage,
    /// 等待超過上限。Swift 端的工作可能還在背景跑，晚到的回呼會被安全丟棄。
    Timeout,
    /// Sumi 已有一個裝置端模型請求在跑（含逾時後仍在背景跑的）；不平行送第二個。
    Busy,
    Other,
}

impl BridgeError {
    /// Swift 狀態碼 → 錯誤。0（成功）不會傳進來。
    pub fn from_code(code: i32) -> BridgeError {
        match code {
            1 => BridgeError::NotInstalled,
            2 => BridgeError::Unsupported,
            3 => BridgeError::OsTooOld,
            5 => BridgeError::ModelUnavailable,
            6 => BridgeError::RateLimited,
            7 => BridgeError::Guardrail,
            8 => BridgeError::ContextExceeded,
            9 => BridgeError::UnsupportedLanguage,
            _ => BridgeError::Other,
        }
    }

    /// log 用的短代號（不含內容）。
    pub fn code(&self) -> &'static str {
        match self {
            BridgeError::NotInstalled => "not_installed",
            BridgeError::Unsupported => "unsupported",
            BridgeError::OsTooOld => "os_too_old",
            BridgeError::ModelUnavailable => "model_unavailable",
            BridgeError::RateLimited => "rate_limited",
            // 被限速時系統也可能報成安全過濾，log 不斷定是內容被擋。
            BridgeError::Guardrail => "guardrail_or_rate_limited",
            BridgeError::ContextExceeded => "context_exceeded",
            BridgeError::UnsupportedLanguage => "unsupported_language",
            BridgeError::Timeout => "timeout",
            BridgeError::Busy => "busy",
            BridgeError::Other => "other",
        }
    }
}

/// Apple Translation 語言包狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackStatus {
    Installed,
    NotDownloaded,
    Unsupported,
    OsTooOld,
}

impl PackStatus {
    fn from_code(code: i32) -> PackStatus {
        match code {
            0 => PackStatus::Installed,
            1 => PackStatus::NotDownloaded,
            3 => PackStatus::OsTooOld,
            _ => PackStatus::Unsupported,
        }
    }
}

/// 裝置端模型可用狀態（`SystemLanguageModel.availability`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmAvailability {
    Available,
    AppleIntelligenceOff,
    DeviceNotEligible,
    ModelNotReady,
    OsTooOld,
    Other,
}

impl FmAvailability {
    fn from_code(code: i32) -> FmAvailability {
        match code {
            0 => FmAvailability::Available,
            1 => FmAvailability::AppleIntelligenceOff,
            2 => FmAvailability::DeviceNotEligible,
            3 => FmAvailability::ModelNotReady,
            5 => FmAvailability::OsTooOld,
            _ => FmAvailability::Other,
        }
    }
}

/// Apple Translation 能不能當引擎（SDK 與執行中的系統都 ≥ 26.4）。
pub fn translation_supported() -> bool {
    unsafe { sumi_apple_translation_supported() == 1 }
}

/// 語言包狀態。Swift 端最多等 2 秒，逾時當不支援。不可在主執行緒呼叫。
pub fn pack_status(src: &str, tgt: &str) -> PackStatus {
    let (s, t) = (cstr(src), cstr(tgt));
    PackStatus::from_code(unsafe { sumi_apple_status(s.as_ptr(), t.as_ptr()) })
}

/// 裝置端模型目前是否可用（每次翻譯前查，計畫 1.3）。
pub fn fm_availability() -> FmAvailability {
    FmAvailability::from_code(unsafe { sumi_fm_availability() })
}

/// Apple Translation 的翻譯策略（macOS 26.4+）。每次呼叫自己帶，沒有全域設定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Strategy {
    /// 快（同時跑約 0.24 秒），當注入防線的比對參照。
    LowLatency,
    /// 品質較好，給使用者看的譯文。
    HighFidelity,
}

impl Strategy {
    fn code(self) -> i32 {
        match self {
            Strategy::LowLatency => 1,
            Strategy::HighFidelity => 2,
        }
    }
}

/// Apple Translation 翻譯，最多等 `limit`。
pub fn translate(
    src: &str,
    tgt: &str,
    text: &str,
    strategy: Strategy,
    limit: Duration,
) -> Result<String, BridgeError> {
    let (s, t, x) = (cstr(src), cstr(tgt), cstr(text));
    wait_reply(limit, |ctx| unsafe {
        sumi_apple_translate(s.as_ptr(), t.as_ptr(), x.as_ptr(), strategy.code(), ctx, on_done)
    })
}

/// 裝置端模型同時只允許一個請求（模型全系統共用、一次只處理一個；平行送只會互相排隊、更容易被限速）。
/// Swift 回呼真正回來時才放開——逾時後仍在背景跑的請求也算佔用。
static FM_BUSY: AtomicBool = AtomicBool::new(false);

/// 裝置端模型翻譯，最多等 `limit`。`tgt` 例："zh-TW"、"en"。已有請求在跑 → `Busy`（不排隊）。
pub fn fm_translate(tgt: &str, text: &str, limit: Duration) -> Result<String, BridgeError> {
    if FM_BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err(BridgeError::Busy);
    }
    let (t, x) = (cstr(tgt), cstr(text));
    wait_reply(limit, |ctx| unsafe { sumi_fm_translate(t.as_ptr(), x.as_ptr(), ctx, on_fm_done) })
}

extern "C" fn on_fm_done(ctx: *mut c_void, code: i32, msg: *const c_char) {
    FM_BUSY.store(false, Ordering::Release);
    on_done(ctx, code, msg);
}

/// 預熱裝置端模型（非同步，立即返回）。Swift 端一定帶 promptPrefix（issues #22）。
pub fn fm_prewarm(tgt: &str) {
    let t = cstr(tgt);
    unsafe { sumi_fm_prewarm(t.as_ptr()) }
}

/// 只轉 Big5 編不出來的字（決策 F）。
pub fn hans_to_hant_gated(text: &str) -> String {
    let c = cstr(text);
    take_string(unsafe { sumi_apple_hans_to_hant_gated(c.as_ptr()) }).unwrap_or_else(|| text.to_string())
}

/// 系統語言辨識（NaturalLanguage，信心 ≥ 0.8），回原始語言碼（如 "fr"、"zh-Hant"）。
pub fn detect_language(text: &str) -> Option<String> {
    let c = cstr(text);
    take_string(unsafe { sumi_apple_detect_language(c.as_ptr()) })
}

// ── 內部 ──

type Reply = (i32, String);

/// 把 Sender 交給 Swift 當 ctx，等回呼最多 `limit`。
/// 逾時後 Swift 晚到的回呼仍會在 on_done 釋放 ctx，送出失敗被忽略，不會 use-after-free。
fn wait_reply(limit: Duration, call: impl FnOnce(*mut c_void)) -> Result<String, BridgeError> {
    let (tx, rx) = mpsc::channel::<Reply>();
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    call(ctx);
    match rx.recv_timeout(limit) {
        Ok((0, out)) => Ok(out),
        Ok((code, _)) => Err(BridgeError::from_code(code)),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(BridgeError::Timeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(BridgeError::Other),
    }
}

extern "C" fn on_done(ctx: *mut c_void, code: i32, msg: *const c_char) {
    // SAFETY: ctx 是 wait_reply 交出去的 Box<Sender>，Swift 端保證每次呼叫只回呼一次。
    let tx = unsafe { Box::from_raw(ctx as *mut mpsc::Sender<Reply>) };
    let s = if msg.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned()
    };
    let _ = tx.send((code, s));
}

fn take_string(p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: p 是 Swift strdup 回來的 C 字串，讀完以 sumi_apple_free 釋放一次。
    unsafe {
        let out = CStr::from_ptr(p).to_string_lossy().into_owned();
        sumi_apple_free(p);
        Some(out)
    }
}

/// C 字串不能有內部 NUL；剪貼簿文字偶爾會有，直接去掉。
fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("NUL removed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_map() {
        assert_eq!(BridgeError::from_code(1), BridgeError::NotInstalled);
        assert_eq!(BridgeError::from_code(2), BridgeError::Unsupported);
        assert_eq!(BridgeError::from_code(3), BridgeError::OsTooOld);
        assert_eq!(BridgeError::from_code(4), BridgeError::Other);
        assert_eq!(BridgeError::from_code(5), BridgeError::ModelUnavailable);
        assert_eq!(BridgeError::from_code(6), BridgeError::RateLimited);
        assert_eq!(BridgeError::from_code(7), BridgeError::Guardrail);
        assert_eq!(BridgeError::from_code(8), BridgeError::ContextExceeded);
        assert_eq!(BridgeError::from_code(9), BridgeError::UnsupportedLanguage);
        assert_eq!(BridgeError::from_code(42), BridgeError::Other);
    }

    #[test]
    fn status_codes_map() {
        assert_eq!(PackStatus::from_code(0), PackStatus::Installed);
        assert_eq!(PackStatus::from_code(1), PackStatus::NotDownloaded);
        assert_eq!(PackStatus::from_code(2), PackStatus::Unsupported);
        assert_eq!(PackStatus::from_code(3), PackStatus::OsTooOld);
        assert_eq!(FmAvailability::from_code(0), FmAvailability::Available);
        assert_eq!(FmAvailability::from_code(1), FmAvailability::AppleIntelligenceOff);
        assert_eq!(FmAvailability::from_code(5), FmAvailability::OsTooOld);
        assert_eq!(FmAvailability::from_code(4), FmAvailability::Other);
    }

    #[test]
    fn interior_nul_is_stripped() {
        assert_eq!(cstr("a\0b").as_bytes(), b"ab");
    }

    /// 橋接真的連進測試二進位、同步函式會返回（不依賴本機有沒有 Apple Intelligence）。
    #[test]
    fn bridge_links_and_returns() {
        let _ = translation_supported();
        let _ = fm_availability();
        assert_eq!(hans_to_hant_gated("abc"), "abc");
        assert_eq!(detect_language("Bonjour tout le monde, comment allez-vous aujourd'hui ?").as_deref(), Some("fr"));
        assert_eq!(detect_language("ok"), None);
    }

    /// 逾時不會卡住，也不會讓晚到的回呼出事（用永遠不回呼的假呼叫模擬）。
    #[test]
    fn wait_reply_times_out() {
        let leaked = std::sync::Mutex::new(None);
        let r = wait_reply(Duration::from_millis(20), |ctx| {
            *leaked.lock().unwrap() = Some(ctx as usize);
        });
        assert_eq!(r, Err(BridgeError::Timeout));
        // 模擬 Swift 晚到的回呼：釋放 ctx、送出失敗被忽略。
        let ctx = leaked.lock().unwrap().take().unwrap() as *mut c_void;
        on_done(ctx, 0, std::ptr::null());
    }

    #[test]
    fn only_one_model_request_at_a_time() {
        // 模擬一個請求在跑（含逾時後仍在背景的）：第二個直接 Busy，不呼叫 Swift。
        FM_BUSY.store(true, Ordering::Release);
        assert_eq!(fm_translate("zh-TW", "hello", Duration::from_millis(1)), Err(BridgeError::Busy));
        // Swift 回呼回來才放開。
        let r = wait_reply(Duration::from_secs(1), |ctx| on_fm_done(ctx, 7, std::ptr::null()));
        assert_eq!(r, Err(BridgeError::Guardrail));
        assert!(!FM_BUSY.load(Ordering::Acquire));
    }

    #[test]
    fn wait_reply_maps_codes() {
        let ok = wait_reply(Duration::from_secs(1), |ctx| {
            let s = CString::new("譯文").unwrap();
            on_done(ctx, 0, s.as_ptr());
        });
        assert_eq!(ok.as_deref(), Ok("譯文"));
        let err = wait_reply(Duration::from_secs(1), |ctx| on_done(ctx, 1, std::ptr::null()));
        assert_eq!(err, Err(BridgeError::NotInstalled));
    }
}
