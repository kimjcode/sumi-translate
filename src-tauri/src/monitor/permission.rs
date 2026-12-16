//! 輸入監控（Input Monitoring）權限檢查與系統設定導引。
//!
//! Sumi 只用 ListenOnly 的 CGEventTap（只聽不攔），在 macOS 10.15 起歸「輸入監控」管，
//! 不需要 Accessibility（27.3 起改名「覆蓋系統與 App 防護」，等於整機控制權）。

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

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

/// 程序啟動當下 preflight 是否已授權（`record_launch_state` 設一次）。
/// 用來分辨「執行中才授權、還沒重開」和「已重開、只是還沒按鍵」。
static GRANTED_AT_LAUNCH: AtomicBool = AtomicBool::new(false);

/// 在 setup 早期呼叫一次，記下啟動當下的授權狀態。
pub fn record_launch_state() {
    GRANTED_AT_LAUNCH.store(is_granted(), Ordering::Relaxed);
}

pub fn granted_at_launch() -> bool {
    GRANTED_AT_LAUNCH.load(Ordering::Relaxed)
}

/// 設定頁顯示用的權限狀態（`permission_status` 指令回傳值）：
/// - `denied`：還沒授權輸入監控
/// - `needs_restart`：執行中才拿到權限（啟動時沒有）、還沒收到其他 App 的按鍵 → 要重開 Sumi 才生效
/// - `waiting_first_key`：啟動時就有權限、只是還沒收到按鍵 → 已就緒，不需要重開
/// - `ready`：監聽確實收到過按鍵
pub fn status(granted_now: bool, granted_at_launch: bool, key_seen: bool) -> &'static str {
    if !granted_now {
        "denied"
    } else if key_seen {
        "ready"
    } else if granted_at_launch {
        "waiting_first_key"
    } else {
        "needs_restart"
    }
}

#[cfg(test)]
mod tests {
    use super::status;

    #[test]
    fn denied_when_not_granted_now() {
        assert_eq!(status(false, false, false), "denied");
        assert_eq!(status(false, true, false), "denied");
        assert_eq!(status(false, true, true), "denied");
    }

    #[test]
    fn ready_once_a_key_is_seen() {
        assert_eq!(status(true, true, true), "ready");
        assert_eq!(status(true, false, true), "ready");
    }

    #[test]
    fn granted_during_run_needs_restart() {
        assert_eq!(status(true, false, false), "needs_restart");
    }

    #[test]
    fn granted_at_launch_only_waits_for_first_key() {
        assert_eq!(status(true, true, false), "waiting_first_key");
    }
}
