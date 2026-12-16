//! 輸入監控（Input Monitoring）權限檢查與系統設定導引。
//!
//! Sumi 只用 ListenOnly 的 CGEventTap（只聽不攔），在 macOS 10.15 起歸「輸入監控」管，
//! 不需要 Accessibility（27.3 起改名「覆蓋系統與 App 防護」，等於整機控制權）。

use std::process::Command;

// core-graphics 0.25 沒有綁這兩個函式；比照 mod.rs 的 CGEventTapEnable 直接宣告，不新增任何 crate。
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// 目前 process 是否已有「監聽事件」（輸入監控）權限。不會跳任何視窗。
    fn CGPreflightListenEventAccess() -> bool;
    /// 要求輸入監控權限：macOS 26.x 會跳系統框並把 App 列進清單；27.3 起不一定跳框。
    fn CGRequestListenEventAccess() -> bool;
}

/// 是否已授權輸入監控。所有「能不能開始監聽」的判斷都用這個：
/// 沒權限時 tap 仍會建立成功、只是鍵盤事件被系統悄悄移除，不能看 tap 有沒有建起來。
pub fn is_granted() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

/// 要求權限（呼叫時機應在 App 自己的說明之後；必須在主執行緒呼叫）。
pub fn request() -> bool {
    unsafe { CGRequestListenEventAccess() }
}

/// 打開「系統設定 → 隱私權與安全性 → 輸入監控」。27.3 起系統不一定跳框，要靠使用者在這頁按＋加入 Sumi。
pub fn open_settings_pane() {
    let result = Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
        .spawn();
    if let Err(e) = result {
        log::error!("failed to open Input Monitoring settings pane: {e}");
    }
}
