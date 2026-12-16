//! 全域監聽層：雙擊 ⌘C 偵測、Esc / 點擊浮窗外關閉。OS 層邏輯只放這裡。
//!
//! 紅線：tap 一律 ListenOnly（只聽不攔），不得攔截或注入事件——那需要比「輸入監控」大得多的權限。
//! 鍵盤監聽用手寫 CGEventTap（core-graphics），只讀 keycode 與 modifier flags，
//! 刻意不做 keycode→字元轉換：TIS/TSM API 在新版 macOS 只能於主執行緒呼叫，
//! rdev 在監聽 callback 裡呼叫它導致整個 App 被 dispatch assertion 殺掉（見 docs/spike-01.md）。

pub mod double_press;
pub mod filter;
pub mod pasteboard;
pub mod permission;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use core_foundation::base::TCFType;
use core_foundation::mach_port::{CFMachPort, CFMachPortRef};
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventType, CallbackResult, EventField,
};

// CGEventTapEnable 在 core-graphics 0.25 沒有公開（只有 CGEventTap::enable() 用得到，
// 但 with_enabled 不把 tap 交給 callback）。直接綁這個公開的 ApplicationServices C 函式，
// 讓 callback 在系統停用 tap 時就地重新啟用（M1）。不新增任何 crate。
extern "C" {
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}
use tauri::{AppHandle, Manager};

use crate::pipeline;
use crate::settings::SettingsState;
use crate::windows::glance;
use double_press::{DoublePressDetector, Press};

/// kVK_ANSI_C：實體 C 鍵位的 keycode（與輸入法/語言無關）。
const KEYCODE_C: i64 = 8;
/// kVK_Escape。浮窗永不取得鍵盤焦點，Esc 只能在全域監聽層處理。
const KEYCODE_ESCAPE: i64 = 53;
/// kVK_Return。⌘↩ 展開到 Workbench——同 Esc，浮窗收不到鍵盤事件，只能在這裡攔。
const KEYCODE_RETURN: i64 = 36;

/// tap 啟動後是否收到過「送往其他 App」的鍵盤事件。授權輸入監控後可能要重開 Sumi 才真的收得到，
/// 光看權限查詢會誤判「已就緒」；設定頁用這個判斷監聽是否真的生效。
static KEYBOARD_EVENT_SEEN: AtomicBool = AtomicBool::new(false);

/// 背景監聽是否已實際收到鍵盤事件（設定頁顯示「已就緒」的條件）。
pub fn keyboard_events_seen() -> bool {
    KEYBOARD_EVENT_SEEN.load(Ordering::Relaxed)
}

/// 啟動全域監聽。等到輸入監控權限就緒才建立 event tap。
/// 授權後可能仍要重開 Sumi 才收得到鍵盤事件（macOS 27.3 待實機確認），見 `keyboard_events_seen`。
pub fn spawn(app: AppHandle) {
    thread::spawn(move || {
        let mut waited = false;
        while !permission::is_granted() {
            if !waited {
                log::info!("waiting for Input Monitoring permission before starting event tap");
                waited = true;
            }
            thread::sleep(Duration::from_secs(1));
        }
        log::info!("Input Monitoring permission OK, starting global event listener");
        run_listener(app);
    });
}

fn run_listener(app: AppHandle) {
    // callback 是 Fn（非 FnMut），且只會在本執行緒的 run loop 被呼叫 → RefCell/Cell 即可。
    let detector = RefCell::new(DoublePressDetector::new());
    // 第一次 ⌘C 按下時的 changeCount 基準（複製發生前的值）。
    let baseline_cc = Cell::new(0isize);
    // M1：保留 tap 的 mach port，讓 callback 在系統停用 tap 時就地 re-enable。
    // 建立順序是雞生蛋：callback 先寫好（借用此 cell），tap 建好後才把 port 填進去。
    let tap_port: RefCell<Option<CFMachPort>> = RefCell::new(None);

    let callback = |_proxy: core_graphics::event::CGEventTapProxy, etype, event: &CGEvent| {
        match etype {
            CGEventType::KeyDown => {
                note_keyboard_event(event);
                on_key_down(&app, &detector, &baseline_cc, event)
            }
            CGEventType::KeyUp => {
                if keycode(event) == KEYCODE_C {
                    detector.borrow_mut().on_release();
                }
            }
            CGEventType::LeftMouseDown
            | CGEventType::RightMouseDown
            | CGEventType::OtherMouseDown => on_mouse_down(&app, event),
            // 系統因 callback 過慢或使用者操作而停用 tap 時會收到這兩種事件。
            // 不重啟就會「雙擊靜默死掉直到重啟 App」(M1)；就地 re-enable。
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                log::warn!("event tap disabled by system ({etype:?}); re-enabling");
                if let Some(port) = tap_port.borrow().as_ref() {
                    unsafe { CGEventTapEnable(port.as_concrete_TypeRef(), true) };
                }
            }
            _ => {}
        }
        CallbackResult::Keep
    };

    // 手動建 tap（不用 with_enabled）才能在建好後把 mach port 交給 callback 重啟用。
    let tap = match unsafe {
        CGEventTap::new_unchecked(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            // ListenOnly：被動監聽，絕不攔截/修改事件，不影響正常複製行為。
            CGEventTapOptions::ListenOnly,
            vec![
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::LeftMouseDown,
                CGEventType::RightMouseDown,
                CGEventType::OtherMouseDown,
            ],
            callback,
        )
    } {
        Ok(t) => t,
        Err(()) => {
            // 建 tap 失敗時優雅降級：App 照常活著，只是雙擊不會動。
            // 注意：沒有輸入監控權限時 tap 照樣建立成功（遮罩含滑鼠事件，系統只移除鍵盤事件），
            // 不會走到這裡——權限一律用 permission::is_granted() 判斷。
            log::error!("failed to create CGEventTap; double Cmd+C trigger disabled");
            return;
        }
    };

    // tap 建好 → 把 mach port 交給 callback（供 re-enable）→ 掛上本執行緒 run loop → 啟用 → 阻塞處理。
    *tap_port.borrow_mut() = Some(tap.mach_port().clone());
    let loop_source = tap
        .mach_port()
        .create_runloop_source(0)
        .expect("failed to create run loop source for event tap");
    CFRunLoop::get_current().add_source(&loop_source, unsafe { kCFRunLoopCommonModes });
    tap.enable();
    CFRunLoop::run_current();
}

/// 第一次收到送往其他 App 的鍵盤事件時記一次 log（不含鍵碼或任何內容），並標記監聽已生效。
/// 只算其他 App 的事件：Sumi 自己在前景時，沒權限也可能收得到送給自己的按鍵，會誤判。
fn note_keyboard_event(event: &CGEvent) {
    if KEYBOARD_EVENT_SEEN.load(Ordering::Relaxed) {
        return;
    }
    let target = event.get_integer_value_field(EventField::EVENT_TARGET_UNIX_PROCESS_ID);
    if target == i64::from(std::process::id()) {
        return;
    }
    KEYBOARD_EVENT_SEEN.store(true, Ordering::Relaxed);
    log::info!("first keyboard event received after listener start");
}

fn keycode(event: &CGEvent) -> i64 {
    event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE)
}

fn on_key_down(
    app: &AppHandle,
    detector: &RefCell<DoublePressDetector>,
    baseline_cc: &Cell<isize>,
    event: &CGEvent,
) {
    let code = keycode(event);
    if code == KEYCODE_C {
        let cmd_held = event.get_flags().contains(CGEventFlags::CGEventFlagCommand);
        let autorepeat =
            event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
        if !cmd_held || autorepeat {
            return;
        }
        let window_ms = app
            .state::<SettingsState>()
            .double_press_ms
            .load(Ordering::Relaxed);
        match detector
            .borrow_mut()
            .on_press(Instant::now(), Duration::from_millis(window_ms))
        {
            // 第一次按下：記下複製發生「前」的 changeCount 當基準。
            Press::Started => {
                baseline_cc.set(pasteboard::change_count());
                // 計畫 1.6：第一下就預熱裝置端模型（10 秒內最多一次、非同步，不阻塞 event tap）。
                crate::router::prewarm(&app.state::<SettingsState>().snapshot());
            }
            // 雙擊成立：交給主執行緒依「這次有沒有新複製」分流。
            Press::Fired => {
                log::info!("double Cmd+C detected");
                dispatch_double_press(app, baseline_cc.get());
            }
            Press::Ignored => {}
        }
    } else if code == KEYCODE_ESCAPE && glance::is_visible(app) {
        glance::hide(app, "esc");
    } else if code == KEYCODE_RETURN
        && event.get_flags().contains(CGEventFlags::CGEventFlagCommand)
        && glance::is_visible(app)
    {
        // ⌘↩：展開到 Workbench。只在 Glance 顯示時生效，不影響系統其他 ⌘↩。
        log::info!("Cmd+Return on Glance → expand to Workbench");
        crate::workbench::expand_from_glance(app);
    }
}

/// 雙擊成立後在主執行緒分流：有新複製 → 翻譯（Glance）；無新複製 → 開空白 Workbench。
/// 在主執行緒讀 changeCount（此時第一次 ⌘C 的複製已落地，比 tap 當下更可靠）。
fn dispatch_double_press(app: &AppHandle, baseline: isize) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        if pasteboard::change_count() > baseline {
            log::info!("→ new copy, translate (Glance)");
            pipeline::handle_on_main(app2);
        } else {
            log::info!("→ no new copy, open blank Workbench");
            crate::workbench::open_blank(&app2);
        }
    });
}

fn on_mouse_down(app: &AppHandle, event: &CGEvent) {
    if !glance::is_visible(app) {
        return;
    }
    let location = event.location();
    if glance::contains_point(app, location.x, location.y) {
        // 點在浮窗內：視為活動，重置閒置計時。
        glance::touch_idle(app);
    } else {
        // 點別處：等同失焦，關閉。
        glance::hide(app, "click-outside");
    }
}
