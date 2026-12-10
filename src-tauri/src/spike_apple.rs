//! Spike（spike/apple-translation）：Apple Translation framework 的 Rust FFI 封裝。
//! Swift 端見 `swift/AppleTranslation.swift`，由 build.rs 編成 static lib。
//! 不屬於 providers 正式程式；僅供 spike 量測與 CI 建置驗證。
//! 紅線：此模組不 log 任何原文或譯文。

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::mpsc;

type Callback = extern "C" fn(*mut c_void, i32, *const c_char);

extern "C" {
    fn sumi_apple_status(src: *const c_char, tgt: *const c_char) -> i32;
    fn sumi_apple_translate(
        src: *const c_char,
        tgt: *const c_char,
        text: *const c_char,
        ctx: *mut c_void,
        cb: Callback,
    );
    fn sumi_apple_reset();
    fn sumi_apple_set_strategy(v: i32);
    fn sumi_apple_strategy_supported() -> i32;
    fn sumi_apple_hans_to_hant(text: *const c_char) -> *mut c_char;
    fn sumi_apple_free(p: *mut c_char);
}

/// 策略切換是否生效（SDK ≥ 26.4 編譯 且 執行在 macOS ≥ 26.4）。
pub fn strategy_supported() -> bool {
    unsafe { sumi_apple_strategy_supported() == 1 }
}

/// 簡→繁後處理（Foundation StringTransform "Hans-Hant"）。
pub fn hans_to_hant(text: &str) -> String {
    let c = cstr(text);
    unsafe {
        let p = sumi_apple_hans_to_hant(c.as_ptr());
        if p.is_null() {
            return text.to_string();
        }
        let out = CStr::from_ptr(p).to_string_lossy().into_owned();
        sumi_apple_free(p);
        out
    }
}

/// 0 系統預設 · 1 lowLatency · 2 highFidelity（macOS 26.4+）。
pub fn set_strategy(v: i32) {
    unsafe { sumi_apple_set_strategy(v) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackStatus {
    Installed,
    NotDownloaded,
    Unsupported,
    OsTooOld,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum AppleError {
    NotInstalled,
    Unsupported(String),
    OsTooOld,
    Other(String),
}

pub fn status(src: &str, tgt: &str) -> PackStatus {
    let (s, t) = (cstr(src), cstr(tgt));
    match unsafe { sumi_apple_status(s.as_ptr(), t.as_ptr()) } {
        0 => PackStatus::Installed,
        1 => PackStatus::NotDownloaded,
        3 => PackStatus::OsTooOld,
        _ => PackStatus::Unsupported,
    }
}

extern "C" fn on_done(ctx: *mut c_void, code: i32, msg: *const c_char) {
    // SAFETY: ctx 是 translate_blocking 交出去的 Box<Sender>，Swift 端保證只回呼一次。
    let tx = unsafe { Box::from_raw(ctx as *mut mpsc::Sender<(i32, String)>) };
    let s = if msg.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned()
    };
    let _ = tx.send((code, s));
}

/// 阻塞直到 Apple 回傳。session 依語言對快取在 Swift 端（第二次起是熱路徑）。
pub fn translate_blocking(src: &str, tgt: &str, text: &str) -> Result<String, AppleError> {
    let (s, t, x) = (cstr(src), cstr(tgt), cstr(text));
    let (tx, rx) = mpsc::channel::<(i32, String)>();
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    unsafe { sumi_apple_translate(s.as_ptr(), t.as_ptr(), x.as_ptr(), ctx, on_done) };
    let (code, msg) = rx.recv().map_err(|e| AppleError::Other(e.to_string()))?;
    match code {
        0 => Ok(msg),
        1 => Err(AppleError::NotInstalled),
        2 => Err(AppleError::Unsupported(msg)),
        3 => Err(AppleError::OsTooOld),
        _ => Err(AppleError::Other(msg)),
    }
}

/// 丟掉快取 session，下一次呼叫走冷啟動。
pub fn reset_sessions() {
    unsafe { sumi_apple_reset() }
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("no interior NUL")
}

/// Spike 用 Tauri command：確保橋接真的被連進出貨的 Sumi 二進位（Q5 建置驗證用），
/// 前端不呼叫它。
#[tauri::command]
pub async fn spike_apple_translate(
    src: String,
    tgt: String,
    text: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || translate_blocking(&src, &tgt, &text))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:?}"))
}

/// Bench 用：走既有 Google provider（不改 providers），key 從 Keychain 讀（同 settings.rs 的 service/account）。
/// 回傳譯文；key 不會出現在回傳或錯誤字串裡（ProviderError::user_message 已去敏）。
pub fn google_for_bench(text: &str, target: &str) -> Result<String, String> {
    // 每次執行只讀 Keychain 一次（成功或失敗都快取）：bench 不在該項目的存取清單內，
    // 每讀一次就跳一次密碼框（實測踩到：20 段樣本跳 20 次）。
    static KEY: std::sync::OnceLock<Result<String, String>> = std::sync::OnceLock::new();
    let key = KEY
        .get_or_init(|| {
            keyring::Entry::new("com.kimj.sumi", "google_api_key")
                .and_then(|e| e.get_password())
                .map_err(|_| "Google API key not found in Keychain".to_string())
        })
        .clone()?;
    let client = crate::providers::http_client();
    tauri::async_runtime::block_on(crate::providers::translate(
        crate::providers::Provider::Google,
        &client,
        &key,
        text,
        target,
    ))
    .map(|t| t.text)
    .map_err(|e| e.user_message(crate::providers::Provider::Google))
}

/// 某行程的 RSS（KB），用 `ps` 取（spike 專用，不加 crate）。
fn rss_kb(pid: &str) -> Option<u64> {
    let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", pid]).output().ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}

/// translationd（系統翻譯服務，翻譯實際在這個行程做）的 PID。
fn translationd_pid() -> Option<String> {
    let o = std::process::Command::new("pgrep").args(["-x", "translationd"]).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().next().map(|s| s.trim().to_string())
}

fn log_rss(phase: &str) {
    let me = std::process::id().to_string();
    let d = translationd_pid();
    log::info!(
        "spike_apple rss: phase={phase} app_kb={:?} translationd_pid={:?} translationd_kb={:?}",
        rss_kb(&me),
        d,
        d.as_deref().and_then(rss_kb)
    );
}

fn timed(name: &str, phase: &str, v: i32) {
    set_strategy(v);
    let t = std::time::Instant::now();
    let r = translate_blocking("en", "zh-Hant", "The build finished successfully in 42 seconds.");
    log::info!(
        "spike_apple selftest: phase={phase} strategy={name} ok={} chars={} ms={}",
        r.is_ok(),
        r.as_ref().map(|s| s.chars().count()).unwrap_or(0),
        t.elapsed().as_millis()
    );
}

/// Spike 自我測試：環境變數 SUMI_SPIKE_APPLE_SELFTEST=1 時，在真正的 Sumi App 行程內（NSApp 事件迴圈在跑）
/// 呼叫 Apple 翻譯並量：啟動後首次、熱路徑、閒置 N 秒後首次（SUMI_SPIKE_APPLE_IDLE_SECS，預設 1800），
/// 以及各階段 App 與 translationd 的 RSS。只 log 狀態、耗時、譯文長度與記憶體，不 log 任何文字內容（紅線）。
pub fn selftest_if_requested() {
    if std::env::var_os("SUMI_SPIKE_APPLE_SELFTEST").is_none() {
        return;
    }
    let idle: u64 = std::env::var("SUMI_SPIKE_APPLE_IDLE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1800);
    std::thread::spawn(move || {
        // 等 App 啟動完、記憶體穩定再量基準。
        std::thread::sleep(std::time::Duration::from_secs(5));
        log::info!("spike_apple selftest: strategy_supported={} idle_secs={idle}", strategy_supported());
        log_rss("baseline");
        log::info!("spike_apple selftest: status en->zh-Hant = {:?}", status("en", "zh-Hant"));
        log_rss("after_status");
        for phase in ["first", "warm"] {
            timed("high", phase, 2);
            log_rss(&format!("after_{phase}_high"));
            timed("low", phase, 1);
            log_rss(&format!("after_{phase}_low"));
        }
        std::thread::sleep(std::time::Duration::from_secs(idle));
        log_rss("after_idle");
        for phase in ["idle_first", "idle_warm"] {
            timed("high", phase, 2);
            timed("low", phase, 1);
        }
        log_rss("end");
        log::info!("spike_apple selftest: done");
    });
}
