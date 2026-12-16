//! Glance 浮窗：真 NSPanel（nonactivatingPanel），不搶 focus。
//!
//! 做法：用 Tauri 建一般視窗後，把底層 NSWindow 的 class 換成自訂 NSPanel 子類
//! （覆寫 canBecomeKeyWindow=false），再補上 nonactivatingPanel style mask。
//! 顯示用 orderFrontRegardless、隱藏用 orderOut，全程不經過會搶焦點的路徑。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use objc2::runtime::AnyObject;
use objc2::{define_class, ClassType, MainThreadOnly};
use objc2_app_kit::{NSPanel, NSWindowCollectionBehavior, NSWindowStyleMask};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::settings::SettingsState;

pub const GLANCE_LABEL: &str = "glance";
/// 隱藏前先讓前端淡出（ui-spec：120ms）。
const FADE_OUT_MS: u64 = 130;
/// 翻譯中不算閒置（issues #31）；只留這個安全上限，防止結果永遠沒回來時浮窗一直掛著。
const LOADING_MAX_MS: u64 = 60_000;
pub const WILL_HIDE_EVENT: &str = "glance://will-hide";

define_class!(
    // SAFETY：NSPanel 無子類化限制；本型別無 ivars、不實作 Drop。
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "SumiGlancePanel"]
    pub struct GlancePanel;

    impl GlancePanel {
        // 永不成為 key window：點擊浮窗也不奪走前景 App 的鍵盤焦點。
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

#[derive(Default)]
pub struct GlanceState {
    pub visible: AtomicBool,
    /// 每次 show / 活動 +1；閒置計時器以此判斷自己是否已過期。
    pub idle_generation: AtomicU64,
    /// 正在顯示「翻譯中」：閒置計時暫停（只剩安全上限），結果／錯誤出來才開始算。
    loading: AtomicBool,
    /// 當下可展開到 Workbench 的內容（只有顯示 Result 時有值）。
    /// 浮窗拿不到鍵盤焦點，⌘↩ 由全域 tap 處理，需從這裡取內容。
    expandable: Mutex<Option<Expandable>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expandable {
    pub original: String,
    pub translated: String,
    pub target_lang: String,
    /// 譯文來源（10.3.2：Workbench 開啟時照樣標示）；翻譯中／失敗時是 None。
    pub origin: Option<crate::router::Origin>,
    /// 引擎名稱（例如 Google）；沒有譯文時是空字串。
    pub engine: String,
}

/// 記下當下可展開內容（pipeline 顯示結果、翻譯中、失敗、改用 Apple 翻譯時呼叫）。
pub fn set_expandable(app: &AppHandle, expandable: Expandable) {
    *app.state::<GlanceState>().expandable.lock().expect("expandable poisoned") = Some(expandable);
}

/// 清掉可展開內容（loading / secret / error 時）。
pub fn clear_expandable(app: &AppHandle) {
    *app.state::<GlanceState>().expandable.lock().expect("expandable poisoned") = None;
}

/// 標記浮窗是否正在顯示「翻譯中」（pipeline 每次送出狀態時呼叫，要在 show／touch_idle 之前）。
pub fn set_loading(app: &AppHandle, loading: bool) {
    app.state::<GlanceState>().loading.store(loading, Ordering::SeqCst);
}

/// 取出當下可展開內容（⌘↩ 觸發展開時用）。
pub fn take_expandable(app: &AppHandle) -> Option<Expandable> {
    app.state::<GlanceState>().expandable.lock().expect("expandable poisoned").clone()
}

/// 啟動時建立浮窗（隱藏）並轉成 NSPanel。必須在主執行緒（Tauri setup）呼叫。
pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, GLANCE_LABEL, WebviewUrl::App("index.html".into()))
        .title("Sumi Glance")
        .inner_size(340.0, 136.0)
        .visible(false)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .always_on_top(true)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .accept_first_mouse(true)
        .build()?;
    convert_to_panel(&window)
}

fn convert_to_panel(window: &WebviewWindow) -> tauri::Result<()> {
    let ptr = window.ns_window()? as *mut AnyObject;
    unsafe {
        let class = GlancePanel::class();
        objc2::ffi::object_setClass(ptr.cast(), (class as *const objc2::runtime::AnyClass).cast());
        let panel = &*(ptr as *const NSPanel);
        panel.setStyleMask(panel.styleMask() | NSWindowStyleMask::NonactivatingPanel);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setFloatingPanel(true);
        panel.setHidesOnDeactivate(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
    }
    Ok(())
}

fn with_panel(window: &WebviewWindow, f: impl FnOnce(&NSPanel)) {
    if let Ok(ptr) = window.ns_window() {
        // SAFETY：init 時已將該 NSWindow 換成 NSPanel 子類；只在主執行緒呼叫。
        let panel = unsafe { &*(ptr as *const NSPanel) };
        f(panel);
    }
}

pub fn is_visible(app: &AppHandle) -> bool {
    app.state::<GlanceState>().visible.load(Ordering::SeqCst)
}

/// 在游標附近顯示浮窗（不搶 focus）。任意執行緒可呼叫。
pub fn show_at_cursor(app: &AppHandle) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(window) = app2.get_webview_window(GLANCE_LABEL) else {
            return;
        };
        position_near_cursor(&app2, &window);
        let mut was_on_screen = false;
        with_panel(&window, |panel| {
            was_on_screen = panel.isVisible();
            panel.orderFrontRegardless();
        });
        let flag_was = app2.state::<GlanceState>().visible.swap(true, Ordering::SeqCst);
        // issues #12：旗標 false 但浮窗實際還在畫面上 = 卡住狀態（關閉路徑全被旗標擋掉）。
        if !flag_was && was_on_screen {
            log::warn!("glance show: was STUCK on screen (flag=false, panel visible)");
        } else {
            log::info!("glance show (flag was {flag_was}, panel on screen: {was_on_screen})");
        }
    });
    arm_idle(app, false);
}

/// 隱藏浮窗：先通知前端淡出，120ms 後 orderOut。任意執行緒可呼叫。
/// `reason`：呼叫來源（esc / click-outside / idle / expand / frontend），只供 log 診斷。
pub fn hide(app: &AppHandle, reason: &'static str) {
    let state = app.state::<GlanceState>();
    if !state.visible.swap(false, Ordering::SeqCst) {
        log::info!("glance hide ({reason}) skipped: flag already false");
        return;
    }
    log::info!("glance hide ({reason}): fading out");
    let _ = app.emit_to(GLANCE_LABEL, WILL_HIDE_EVENT, ());
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(FADE_OUT_MS));
        let app3 = app2.clone();
        let _ = app2.run_on_main_thread(move || {
            // 淡出期間若又觸發了 show，放棄這次隱藏。
            if app3.state::<GlanceState>().visible.load(Ordering::SeqCst) {
                log::info!("glance orderOut ({reason}) cancelled: re-shown during fade");
                return;
            }
            let Some(window) = app3.get_webview_window(GLANCE_LABEL) else {
                log::warn!("glance orderOut ({reason}): window not found");
                return;
            };
            let mut still_visible = None;
            with_panel(&window, |panel| {
                panel.orderOut(None);
                still_visible = Some(panel.isVisible());
            });
            match still_visible {
                Some(false) => log::info!("glance orderOut ({reason}) done"),
                // issues #12：orderOut 呼叫了但浮窗仍在畫面上。
                Some(true) => log::warn!("glance orderOut ({reason}) called but panel STILL visible"),
                None => log::warn!("glance orderOut ({reason}): ns_window unavailable"),
            }
        });
    });
}

/// 重置閒置計時：收到結果、滑鼠在浮窗上活動時呼叫。翻譯中的活動不重設（見 `idle_delay_ms`）。
pub fn touch_idle(app: &AppHandle) {
    arm_idle(app, true);
}

/// 閒置多久後關窗（純邏輯，issues #31）：翻譯中只用安全上限，滑鼠活動也不提早開始倒數（回 None = 維持現有計時）；
/// 結果／錯誤出來後才用使用者設定的秒數。
fn idle_delay_ms(loading: bool, from_activity: bool, idle_ms: u64) -> Option<u64> {
    match (loading, from_activity) {
        (true, true) => None,
        (true, false) => Some(LOADING_MAX_MS),
        (false, _) => Some(idle_ms),
    }
}

fn arm_idle(app: &AppHandle, from_activity: bool) {
    let state = app.state::<GlanceState>();
    let idle_ms = app
        .state::<SettingsState>()
        .snapshot()
        .idle_close_ms;
    let Some(delay_ms) = idle_delay_ms(state.loading.load(Ordering::SeqCst), from_activity, idle_ms) else {
        return;
    };
    let generation = state.idle_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        let state = app2.state::<GlanceState>();
        if state.idle_generation.load(Ordering::SeqCst) == generation
            && state.visible.load(Ordering::SeqCst)
        {
            if state.loading.load(Ordering::SeqCst) {
                log::warn!("glance still loading after {}s safety limit", delay_ms / 1000);
            }
            hide(&app2, "idle");
        }
    });
}

/// 全域座標（點，top-left 原點，= CGEvent location 的座標系）是否落在浮窗內。
pub fn contains_point(app: &AppHandle, x_pts: f64, y_pts: f64) -> bool {
    let Some(window) = app.get_webview_window(GLANCE_LABEL) else {
        return false;
    };
    let (Ok(pos), Ok(size), Ok(scale)) = (
        window.outer_position(),
        window.outer_size(),
        window.scale_factor(),
    ) else {
        return false;
    };
    let x = x_pts * scale;
    let y = y_pts * scale;
    x >= pos.x as f64
        && x <= pos.x as f64 + size.width as f64
        && y >= pos.y as f64
        && y <= pos.y as f64 + size.height as f64
}

/// 把浮窗放在游標右下方，並夾在游標所在螢幕的可視工作區內；下方放不下就改放游標上方。
fn position_near_cursor(app: &AppHandle, window: &WebviewWindow) {
    let Ok(cursor) = app.cursor_position() else {
        return;
    };
    let Ok(size) = window.outer_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(2.0);
    let offset_x = 12.0 * scale;
    let offset_y = 18.0 * scale;

    let mut x = cursor.x + offset_x;
    let mut y = cursor.y + offset_y;

    // 注意：不能用 `monitor_from_point(cursor)`——它底層用 CGDisplayBounds（logical 點），
    // 但 cursor_position 是 physical 像素，Retina 上會對不上而回 None。改自己用
    // available_monitors（position/size 皆 physical）比對，座標系才一致。
    if let Some(monitor) = monitor_containing(app, cursor.x, cursor.y) {
        let area = monitor.work_area(); // 可視工作區：已扣掉 Dock 與選單列
        let area_x = area.position.x as f64;
        let area_y = area.position.y as f64;
        let area_w = area.size.width as f64;
        let area_h = area.size.height as f64;
        let min_x = area_x + 8.0;
        let min_y = area_y + 8.0;
        let max_x = (area_x + area_w - size.width as f64 - 8.0).max(min_x);
        let max_y = (area_y + area_h - size.height as f64 - 8.0).max(min_y);
        if y > max_y {
            // 下方（工作區內）放不下 → 改放游標上方，往上長。
            y = cursor.y - size.height as f64 - offset_y;
        }
        x = x.clamp(min_x, max_x);
        y = y.clamp(min_y, max_y);
        log::debug!(
            "glance pos: cursor=({:.0},{:.0}) size=({},{}) work_area=({},{},{},{}) → ({:.0},{:.0})",
            cursor.x, cursor.y, size.width, size.height,
            area_x, area_y, area_w, area_h, x, y
        );
    }

    let _ = window.set_position(PhysicalPosition::new(x as i32, y as i32));
}

/// 找出 physical 座標 (x,y) 落在哪個螢幕（physical 邊界比對）；找不到回主螢幕。
fn monitor_containing(app: &AppHandle, x: f64, y: f64) -> Option<tauri::Monitor> {
    let monitors = app.available_monitors().ok()?;
    for m in &monitors {
        let p = m.position();
        let s = m.size();
        let (mx, my) = (p.x as f64, p.y as f64);
        if x >= mx && x < mx + s.width as f64 && y >= my && y < my + s.height as f64 {
            return Some(m.clone());
        }
    }
    app.primary_monitor().ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_pauses_idle_but_keeps_a_safety_limit() {
        // 開窗顯示「翻譯中」：不用 15 秒，只用安全上限。
        assert_eq!(idle_delay_ms(true, false, 15_000), Some(LOADING_MAX_MS));
        // 翻譯中滑鼠移動：維持現有計時，不提早開始 15 秒倒數。
        assert_eq!(idle_delay_ms(true, true, 15_000), None);
        // 結果／錯誤出來、或之後的滑鼠活動：照使用者設定。
        assert_eq!(idle_delay_ms(false, true, 15_000), Some(15_000));
        assert_eq!(idle_delay_ms(false, false, 6_000), Some(6_000));
    }
}
