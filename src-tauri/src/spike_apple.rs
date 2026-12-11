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
    fn sumi_apple_hans_to_hant_gated(text: *const c_char) -> *mut c_char;
    fn sumi_apple_detect_language(text: *const c_char) -> *mut c_char;
    fn sumi_apple_free(p: *mut c_char);
    fn sumi_fm_availability() -> i32;
    fn sumi_app_is_active() -> i32;
    fn sumi_fm_translate(tgt: *const c_char, text: *const c_char, ctx: *mut c_void, cb: Callback);
    fn sumi_fm_translate_stream(
        tgt: *const c_char,
        text: *const c_char,
        ctx: *mut c_void,
        partial: PartialCallback,
        cb: Callback,
    );
    fn sumi_fm_prewarm(tgt: *const c_char);
    fn sumi_fm_translate_ex(
        tgt: *const c_char,
        src: *const c_char,
        text: *const c_char,
        style: i32,
        use_warm: i32,
        ctx: *mut c_void,
        cb: Callback,
    );
    fn sumi_fm_clear_warm();
}

type PartialCallback = extern "C" fn(*mut c_void, *const c_char);

/// 串流譯文回呼：收到「目前為止的全文」。
pub type PartialFn = Box<dyn Fn(&str) + Send + Sync>;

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

/// 只轉 Big5 編不出來的字（決策 F 草案）。
pub fn hans_to_hant_gated(text: &str) -> String {
    let c = cstr(text);
    unsafe {
        let p = sumi_apple_hans_to_hant_gated(c.as_ptr());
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
    /// 量測用等待逾時（只有 translate_blocking_timeout 會回）。
    Timeout,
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
    translate_wait(src, tgt, text, None)
}

/// 同 translate_blocking，但最多等 `limit`。逾時回 `AppleError::Timeout`，不會卡住呼叫端。
/// 翻譯本身的呼叫方式完全相同，只差在等待有上限（量測用）。逾時後 Swift 端若晚到回呼，
/// on_done 仍會釋放 ctx 的 Sender，送出失敗被忽略，不會 use-after-free。
pub fn translate_blocking_timeout(
    src: &str,
    tgt: &str,
    text: &str,
    limit: std::time::Duration,
) -> Result<String, AppleError> {
    translate_wait(src, tgt, text, Some(limit))
}

fn translate_wait(
    src: &str,
    tgt: &str,
    text: &str,
    limit: Option<std::time::Duration>,
) -> Result<String, AppleError> {
    let (s, t, x) = (cstr(src), cstr(tgt), cstr(text));
    let (tx, rx) = mpsc::channel::<(i32, String)>();
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    unsafe { sumi_apple_translate(s.as_ptr(), t.as_ptr(), x.as_ptr(), ctx, on_done) };
    let (code, msg) = match limit {
        None => rx.recv().map_err(|e| AppleError::Other(e.to_string()))?,
        Some(d) => match rx.recv_timeout(d) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(AppleError::Timeout),
            Err(e) => return Err(AppleError::Other(e.to_string())),
        },
    };
    match code {
        0 => Ok(msg),
        1 => Err(AppleError::NotInstalled),
        2 => Err(AppleError::Unsupported(msg)),
        3 => Err(AppleError::OsTooOld),
        _ => Err(AppleError::Other(msg)),
    }
}

/// 體感實驗：Apple 裝置端語言模型的可用狀態（記錄用字串）。
pub fn fm_availability() -> &'static str {
    match unsafe { sumi_fm_availability() } {
        0 => "available",
        1 => "apple_intelligence_off",
        2 => "device_not_eligible",
        3 => "model_not_ready",
        5 => "os_or_sdk_too_old",
        _ => "other",
    }
}

/// 本 App 此刻是否在前景。
pub fn app_is_active() -> bool {
    unsafe { sumi_app_is_active() == 1 }
}

/// 裝置端模型翻譯，最多等 `limit`。失敗回原因字串（不含原文或譯文）。
pub fn fm_translate_timeout(tgt: &str, text: &str, limit: std::time::Duration) -> Result<String, String> {
    let (t, x) = (cstr(tgt), cstr(text));
    let (tx, rx) = mpsc::channel::<(i32, String)>();
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    unsafe { sumi_fm_translate(t.as_ptr(), x.as_ptr(), ctx, on_done) };
    match rx.recv_timeout(limit) {
        Ok((0, out)) => Ok(out),
        Ok((_, reason)) => Err(reason),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("timeout".into()),
        Err(e) => Err(e.to_string()),
    }
}

struct StreamCtx {
    tx: mpsc::Sender<(i32, String)>,
    on_partial: PartialFn,
}

extern "C" fn on_stream_partial(ctx: *mut c_void, s: *const c_char) {
    if s.is_null() {
        return;
    }
    // SAFETY: ctx 是 fm_translate_stream_timeout 交出去的 Box<StreamCtx>；Swift 保證 partial 都在 done 之前呼叫，
    // done（on_stream_done）才釋放它。
    let c = unsafe { &*(ctx as *const StreamCtx) };
    (c.on_partial)(&unsafe { CStr::from_ptr(s) }.to_string_lossy());
}

extern "C" fn on_stream_done(ctx: *mut c_void, code: i32, msg: *const c_char) {
    // SAFETY: 同上，Swift 端只呼叫一次。
    let c = unsafe { Box::from_raw(ctx as *mut StreamCtx) };
    let s = if msg.is_null() { String::new() } else { unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned() };
    let _ = c.tx.send((code, s));
}

/// 串流版：每段譯文先交給 on_partial，最後回完整譯文。逾時後 Swift 晚到的回呼仍安全（ctx 由 done 釋放）。
pub fn fm_translate_stream_timeout(
    tgt: &str,
    text: &str,
    limit: std::time::Duration,
    on_partial: PartialFn,
) -> Result<String, String> {
    let (t, x) = (cstr(tgt), cstr(text));
    let (tx, rx) = mpsc::channel::<(i32, String)>();
    let ctx = Box::into_raw(Box::new(StreamCtx { tx, on_partial })) as *mut c_void;
    unsafe { sumi_fm_translate_stream(t.as_ptr(), x.as_ptr(), ctx, on_stream_partial, on_stream_done) };
    match rx.recv_timeout(limit) {
        Ok((0, out)) => Ok(out),
        Ok((_, reason)) => Err(reason),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("timeout".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// 根因探測用：指定來源語言（空字串＝不指定）、提示寫法（0 目前／1 明寫翻譯任務）、是否用預熱 session。
pub fn fm_translate_ex(tgt: &str, src: &str, text: &str, style: i32, use_warm: bool, limit: std::time::Duration) -> Result<String, String> {
    let (t, s, x) = (cstr(tgt), cstr(src), cstr(text));
    let (tx, rx) = mpsc::channel::<(i32, String)>();
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    unsafe { sumi_fm_translate_ex(t.as_ptr(), s.as_ptr(), x.as_ptr(), style, use_warm as i32, ctx, on_done) };
    match rx.recv_timeout(limit) {
        Ok((0, out)) => Ok(out),
        Ok((_, reason)) => Err(reason),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("timeout".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// 看不見的字元數（零寬字元、方向控制、BOM、軟連字號、除換行與 tab 外的控制字元）。只回數量，不碰內容。
pub fn hidden_chars(text: &str) -> usize {
    text.chars()
        .filter(|&c| {
            (c.is_control() && c != '\n' && c != '\t' && c != '\r')
                || matches!(c as u32, 0x00AD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF)
        })
        .count()
}

/// 目標語言文字在輸出字母中的比例（中文看漢字、英文看 ASCII 字母）。
fn target_share(output: &str, tgt: &str) -> f64 {
    let letters: Vec<char> = output.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return 1.0;
    }
    let n = letters
        .iter()
        .filter(|&&c| if tgt == "zh" { is_han(c) } else { c.is_ascii_alphabetic() })
        .count();
    n as f64 / letters.len() as f64
}

/// 根因探測：每段文字 × {預熱, 不預熱} × {提示 0, 提示 1} × reps 次，log 只記狀態與比例，不記內容。
/// 預熱組模擬 App：送出前 150ms 才預熱（第一次 ⌘C 到第二次的間隔）。
pub fn fm_rootcause(texts: &[String], reps: u32) {
    use std::collections::BTreeMap;
    let mut tally: BTreeMap<(usize, bool, i32), (u32, u32, u32)> = BTreeMap::new(); // (ok, untranslated, error)
    log::info!("spike fm rootcause: start texts={} reps={reps} availability={}", texts.len(), fm_availability());
    for rep in 0..reps {
        for (ti, text) in texts.iter().enumerate() {
            let src = detect_source(text);
            let tgt = if src == "zh" { "en" } else { "zh" };
            let fm_tgt = if tgt == "zh" { "zh-TW" } else { "en" };
            for warm in [true, false] {
                for style in [0, 1] {
                    if warm {
                        let t = cstr(fm_tgt);
                        unsafe { sumi_fm_prewarm(t.as_ptr()) };
                        std::thread::sleep(std::time::Duration::from_millis(150));
                    } else {
                        unsafe { sumi_fm_clear_warm() };
                    }
                    let t0 = std::time::Instant::now();
                    let r = fm_translate_ex(fm_tgt, &src, text, style, warm, FM_TIMEOUT);
                    let e = tally.entry((ti, warm, style)).or_default();
                    let (status, share) = match &r {
                        Ok(out) if looks_untranslated(text, out, tgt) => { e.1 += 1; ("untranslated", target_share(out, tgt)) }
                        Ok(out) => { e.0 += 1; ("ok", target_share(out, tgt)) }
                        Err(err) => { e.2 += 1; (err.as_str(), 0.0) }
                    };
                    log::info!(
                        "spike fm rootcause: rep={rep} text={ti} len={} hidden={} src={src} warm={warm} style={style} status={status} target_share={share:.2} ms={}",
                        text.chars().count(), hidden_chars(text), t0.elapsed().as_millis()
                    );
                }
            }
        }
    }
    for ((ti, warm, style), (ok, un, err)) in tally {
        log::info!("spike fm rootcause: summary text={ti} warm={warm} style={style} ok={ok} untranslated={un} error={err}");
    }
    log::info!("spike fm rootcause: done");
}

/// 第一次按 ⌘C 時呼叫：fm 模式下預熱「翻成繁中」的 session。10 秒內最多一次（每次複製都會按 ⌘C）。
pub fn fm_prewarm_maybe() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    if !fm_engine() {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if now.saturating_sub(LAST.load(Ordering::Relaxed)) < 10 {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    let t = cstr("zh-TW");
    unsafe { sumi_fm_prewarm(t.as_ptr()) };
    log::info!("spike fm: prewarm requested");
}

/// 實驗引擎：啟動時帶 SUMI_EXPERIMENT_ENGINE=fm 才先走裝置端模型，失敗退回 Apple Translation。
pub fn fm_engine() -> bool {
    static FM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FM.get_or_init(|| {
        let on = std::env::var("SUMI_EXPERIMENT_ENGINE").map(|v| v == "fm").unwrap_or(false);
        if on {
            log::info!("spike fm engine: ON availability={}", fm_availability());
        }
        on
    })
}

const FM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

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

/// translationd 的（PID, 累計 CPU 時間）。用來判斷閒置期間有沒有別的 App 喚醒它。
fn translationd_cpu() -> (Option<String>, Option<String>) {
    let pid = translationd_pid();
    let cpu = pid.as_deref().and_then(|p| {
        let o = std::process::Command::new("ps").args(["-o", "time=", "-p", p]).output().ok()?;
        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
    });
    (pid, cpu)
}

/// 翻一次並回傳 (ok, ms)；不回傳、不 log 文字內容。
/// 閒置重測用的等待上限：翻譯服務閒置後第一次可能收下請求卻永遠不回，卡住本身就是要記錄的結果。
const IDLE_WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// 翻一次並回傳 (ok, timeout, ms)，最多等 IDLE_WAIT_LIMIT。逾時 ms 記為上限值。
fn translate_ms(src: &str, tgt: &str, text: &str) -> (bool, bool, u128) {
    let t = std::time::Instant::now();
    match translate_blocking_timeout(src, tgt, text, IDLE_WAIT_LIMIT) {
        Err(AppleError::Timeout) => (false, true, IDLE_WAIT_LIMIT.as_millis()),
        r => (r.is_ok(), false, t.elapsed().as_millis()),
    }
}

/// Spike 自我測試（App 行程內，NSApp 事件迴圈在跑）。只 log 段號／模式／毫秒／記憶體／PID／CPU 時間，
/// 不 log 任何文字內容（紅線）。以 SUMI_SPIKE_APPLE_SELFTEST 的值選模式：
/// - `1`：早期版本（啟動後首次、熱路徑、閒置 SUMI_SPIKE_APPLE_IDLE_SECS 後首次，各階段 RSS）
/// - `mem`：記憶體基準 (c)。啟動 5 秒後 highFidelity、lowLatency 各翻一次固定短句，之後不再呼叫。
/// - `idle`：檢查點 0 的閒置重測。每種模式（先 lowLatency 再 highFidelity）：閒置 IDLE_SECS →
///   第一次翻譯 → 再翻一次（熱路徑）。文字從 SUMI_SPIKE_APPLE_TEXT_FILE 讀；方向 SUMI_SPIKE_APPLE_PAIR
///   （預設 `en>zh-Hant`）；log 用 SUMI_SPIKE_APPLE_LABEL（例如 `#9`）當段號；
///   SUMI_SPIKE_APPLE_ROUNDS 輪數（預設 1，每輪 low、high 各一次）。等待上限 10 秒，逾時記 timeout=true。
pub fn selftest_if_requested() {
    let Some(mode) = std::env::var("SUMI_SPIKE_APPLE_SELFTEST").ok() else {
        return;
    };
    let idle: u64 = std::env::var("SUMI_SPIKE_APPLE_IDLE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1800);
    match mode.as_str() {
        "mem" => {
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(5));
                timed("high", "mem", 2);
                timed("low", "mem", 1);
                log::info!("spike_apple selftest: mem translations done");
            });
        }
        "idle" => {
            let text = std::env::var("SUMI_SPIKE_APPLE_TEXT_FILE")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| t.trim().to_string())
                .unwrap_or_else(|| "The build finished successfully in 42 seconds.".into());
            let pair = std::env::var("SUMI_SPIKE_APPLE_PAIR").unwrap_or_else(|_| "en>zh-Hant".into());
            let (src, tgt) = pair.split_once('>').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("en".into(), "zh-Hant".into()));
            let label = std::env::var("SUMI_SPIKE_APPLE_LABEL").unwrap_or_else(|_| "fixed".into());
            // 每輪 = lowLatency、highFidelity 各一次（各自先閒置 IDLE_SECS）。
            let rounds: u32 = std::env::var("SUMI_SPIKE_APPLE_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
            std::thread::spawn(move || {
                log::info!("spike_apple idle: start label={label} idle_secs={idle} rounds={rounds} strategy_supported={}", strategy_supported());
                for (round, (name, v)) in (1..=rounds).flat_map(|r| [(r, ("low", 1)), (r, ("high", 2))]) {
                    log::info!("spike_apple idle: round={round} mode={name}");
                    let (pid0, cpu0) = translationd_cpu();
                    log::info!("spike_apple idle: mode={name} idle_begin translationd_pid={pid0:?} cpu={cpu0:?}");
                    std::thread::sleep(std::time::Duration::from_secs(idle));
                    let (pid1, cpu1) = translationd_cpu();
                    let woken = pid0 != pid1 || cpu0 != cpu1;
                    log::info!("spike_apple idle: mode={name} idle_end translationd_pid={pid1:?} cpu={cpu1:?} woken_during_idle={woken}");
                    set_strategy(v);
                    let (ok1, to1, ms1) = translate_ms(&src, &tgt, &text);
                    log::info!("spike_apple idle: label={label} mode={name} phase=idle_first ok={ok1} timeout={to1} ms={ms1}");
                    let (ok2, to2, ms2) = translate_ms(&src, &tgt, &text);
                    log::info!("spike_apple idle: label={label} mode={name} phase=warm ok={ok2} timeout={to2} ms={ms2}");
                }
                log::info!("spike_apple idle: done");
            });
        }
        "fm" => fm_probe(),
        // 根因探測：SUMI_SPIKE_FM_TEXT_FILE（段落以單獨一行 --- 分隔）、SUMI_SPIKE_FM_REPS（預設 6）。
        "fmrc" => {
            let texts: Vec<String> = std::env::var("SUMI_SPIKE_FM_TEXT_FILE")
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| t.split("\n---\n").map(|s| s.trim_end_matches('\n').to_string()).filter(|s| !s.trim().is_empty()).collect())
                .unwrap_or_default();
            let reps = std::env::var("SUMI_SPIKE_FM_REPS").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(5));
                fm_rootcause(&texts, reps);
            });
        }
        _ => legacy_selftest(idle),
    }
}

/// 背景限速探測（SUMI_SPIKE_APPLE_SELFTEST=fm）：App 在背景時連續呼叫裝置端模型，
/// 看會不會被 rate_limited。先連發 SUMI_SPIKE_FM_BURST 次（預設 30），再每隔
/// SUMI_SPIKE_FM_GAP_SECS 秒（預設 20）呼叫一次，共 SUMI_SPIKE_FM_CALLS 次（預設 90，約 30 分鐘）。
/// 用的是固定的公開測試句（第三輪題目），不是剪貼簿內容。log 只記狀態、毫秒、前景與否。
fn fm_probe() {
    let env = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (burst, calls, gap) = (env("SUMI_SPIKE_FM_BURST", 30), env("SUMI_SPIKE_FM_CALLS", 90), env("SUMI_SPIKE_FM_GAP_SECS", 20));
    std::thread::spawn(move || {
        const TEXTS: [&str; 2] = [
            "Restore default settings",
            "WARN [api-server] Connection pool exhausted (64/64); incoming requests are being queued. Consider raising max_connections or shortening the idle timeout.",
        ];
        std::thread::sleep(std::time::Duration::from_secs(5));
        log::info!("spike fm probe: start availability={} burst={burst} calls={calls} gap_secs={gap}", fm_availability());
        let (mut ok, mut limited, mut other) = (0u32, 0u32, 0u32);
        for i in 0..(burst + calls) {
            let phase = if i < burst { "burst" } else { "spaced" };
            if i >= burst {
                std::thread::sleep(std::time::Duration::from_secs(gap));
            }
            let text = TEXTS[(i % 2) as usize];
            let active = app_is_active();
            let t = std::time::Instant::now();
            let r = fm_translate_timeout("zh-TW", text, FM_TIMEOUT);
            let ms = t.elapsed().as_millis();
            let status = match &r {
                Ok(_) => { ok += 1; "ok".to_string() }
                Err(e) if e == "rate_limited" => { limited += 1; e.clone() }
                Err(e) => { other += 1; e.clone() }
            };
            log::info!("spike fm probe: i={i} phase={phase} len={} active={active} status={status} ms={ms}", text.chars().count());
        }
        log::info!("spike fm probe: done ok={ok} rate_limited={limited} other_errors={other}");
    });
}

fn legacy_selftest(idle: u64) {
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

// ───────────────────────── 體感實驗：Apple highFidelity 當預設 ─────────────────────────
// 只在 spike 分支。條件：macOS 26.4+、配對模式且兩邊是中文／英文、語言包已裝。
// 任何失敗（未安裝、逾時、其他錯誤）都回 None，由 router 照舊走 MT。
// 關掉：啟動前設 SUMI_EXPERIMENT_APPLE=0。紅線：只 log 引擎、毫秒、字數，不 log 內容。

/// 超過這個長度不送裝置端模型：和 Apple 同時跑時約 1,000 字就可能超過 15 秒逾時，逾時的生成還會在背景繼續跑、拖慢下一次。
/// 正式版改成切段（plan-apple-engine.md 1.7）。
const FM_MAX_CHARS: usize = 800;
const EXPERIMENT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

const STOPWORDS: &[&str] = &[
    "the", "a", "an", "is", "are", "was", "were", "be", "been", "to", "of", "in", "on", "at", "for",
    "with", "from", "by", "as", "and", "or", "but", "not", "no", "it", "its", "this", "that",
    "these", "those", "i", "you", "he", "she", "we", "they", "my", "your", "our", "their", "me",
    "us", "them", "when", "if", "then", "than", "so", "do", "does", "did", "has", "have", "had",
    "will", "would", "can", "could", "should", "may", "might", "please", "there", "here", "what",
    "which", "who", "how", "why", "all", "some", "any", "like", "just", "also", "still", "about",
    "into", "out", "up",
];

fn is_han(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)
}

/// 英文 token：英文字母開頭，後接字母／數字／_'’./:-。
fn latin_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        let cont = c.is_ascii_alphanumeric() || "_'’./:-".contains(c);
        if cur.is_empty() {
            if c.is_ascii_alphabetic() {
                cur.push(c);
            }
        } else if cont {
            cur.push(c);
        } else {
            out.push(std::mem::take(&mut cur));
            if c.is_ascii_alphabetic() {
                cur.push(c);
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 識別字（不算英文詞）：含 _ / . : 數字、駝峰，或長度 > 4 的全大寫。
fn is_identifier(t: &str) -> bool {
    let b: Vec<char> = t.chars().collect();
    t.chars().any(|c| "_/.:".contains(c) || c.is_ascii_digit())
        || b.windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())
        || (b.len() > 4 && b.iter().any(|c| c.is_ascii_alphabetic()) && !b.iter().any(|c| c.is_ascii_lowercase()))
}

/// 「語法骨架」規則（決策 C 草案，原型見 spike/apple-translation/dir_rules.py）：
/// 有漢字且沒有英文虛詞 → 中文；否則比較漢字數和英文詞數（不含識別字）。回傳 "zh" 或 "en"。
pub fn detect_zh_or_en(s: &str) -> &'static str {
    let han = s.chars().filter(|c| is_han(*c)).count();
    if han == 0 {
        return "en";
    }
    let toks = latin_tokens(s);
    let has_stop = toks.iter().any(|t| {
        let w = t.to_lowercase();
        let w = w.trim_matches(|c| ".,:'’".contains(c));
        STOPWORDS.contains(&w)
    });
    if !has_stop {
        return "zh";
    }
    let words = toks.iter().filter(|t| !is_identifier(t)).count();
    if han > words { "zh" } else { "en" }
}

fn is_kana(c: char) -> bool {
    ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{31f0}'..='\u{31ff}').contains(&c)
}

fn is_hangul(c: char) -> bool {
    ('\u{ac00}'..='\u{d7af}').contains(&c) || ('\u{1100}'..='\u{11ff}').contains(&c) || ('\u{3130}'..='\u{318f}').contains(&c)
}

/// 先看文字系統：有假名 → ja；有韓文字母 → ko；有漢字 → 語法骨架判 zh／en。
/// 都沒有（拉丁字母等）回 None，交給系統語言辨識。純邏輯，可單測。
pub fn detect_by_script(s: &str) -> Option<&'static str> {
    if s.chars().any(is_kana) {
        return Some("ja");
    }
    if s.chars().any(is_hangul) {
        return Some("ko");
    }
    if s.chars().any(is_han) {
        return Some(detect_zh_or_en(s));
    }
    None
}

/// 系統語言辨識（NaturalLanguage，信心 ≥ 0.8），回基底語言碼。
fn detect_by_system(s: &str) -> Option<String> {
    let c = cstr(s);
    unsafe {
        let p = sumi_apple_detect_language(c.as_ptr());
        if p.is_null() {
            return None;
        }
        let out = CStr::from_ptr(p).to_string_lossy().into_owned();
        sumi_apple_free(p);
        Some(base(&out))
    }
}

/// 來源語言：文字系統優先；拉丁字母文字至少 15 個字母才信系統辨識（短詞容易誤判），否則當英文。
pub fn detect_source(s: &str) -> String {
    if let Some(code) = detect_by_script(s) {
        return code.to_string();
    }
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= 15 {
        if let Some(code) = detect_by_system(s) {
            return code;
        }
    }
    "en".to_string()
}

fn base(code: &str) -> String {
    code.split(['-', '_']).next().unwrap_or(code).to_lowercase()
}

/// 新使用者模擬：啟動時帶 SUMI_EXPERIMENT_FRESH=1（例如 `open --env SUMI_EXPERIMENT_FRESH=1 Sumi.app`）。
/// 開啟時不讀 Keychain 與 settings.json、也不寫回；設定頁填的 key 只放記憶體。
pub fn fresh_user_sim() -> bool {
    static FRESH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FRESH.get_or_init(|| {
        let on = std::env::var("SUMI_EXPERIMENT_FRESH").map(|v| v == "1").unwrap_or(false);
        if on {
            log::info!("spike fresh-user sim: ON (Keychain/settings.json untouched)");
        }
        on
    })
}

pub fn experiment_enabled() -> bool {
    std::env::var("SUMI_EXPERIMENT_APPLE").map(|v| v != "0").unwrap_or(true) && strategy_supported()
}

/// 配對模式的 Apple 翻譯。回 (譯文, 偵測來源, 實際目標語言碼)；不適用或失敗回 None。
pub fn experiment_translate(
    text: &str,
    my_lang: &str,
    counterpart: &str,
    on_partial: Option<PartialFn>,
) -> Option<(String, String, String)> {
    let (my, cp) = (base(my_lang), base(counterpart));
    let pair_ok = (my == "zh" && cp == "en") || (my == "en" && cp == "zh");
    // 只接繁中：zh-CN 之類的簡中設定不走實驗。
    let zh_code = if my == "zh" { my_lang } else { counterpart };
    let hant = matches!(zh_code.to_lowercase().as_str(), "zh-tw" | "zh-hant" | "zh-hk" | "zh");
    if !pair_ok || !hant {
        log::info!("spike_apple experiment: skip (pair not zh-Hant/en)");
        return None;
    }
    // 來源是「我的語言」→ 翻成對照語言；其他任何語言（含日文等）→ 翻成我的語言。
    let src = detect_source(text);
    let tgt = if src == my { cp.clone() } else { my.clone() };
    let apple = |c: &str| if c == "zh" { "zh-Hant".to_string() } else { c.to_string() };
    let target = if tgt == my { my_lang.to_string() } else { counterpart.to_string() };
    let fm_too_long = text.chars().count() > FM_MAX_CHARS;
    if fm_too_long && fm_engine() {
        log::info!("spike_apple experiment: {} chars > {FM_MAX_CHARS}, skip fm (would time out)", text.chars().count());
    }
    if fm_engine() && !fm_too_long {
        let fm_tgt = if tgt == "zh" { "zh-TW".to_string() } else { tgt.clone() };
        // Apple Translation 同時跑，當作比對參照（也是 AI 失敗時的備案）。
        set_strategy(2);
        let (a_src, a_tgt, a_text) = (apple(&src), apple(&tgt), text.to_string());
        let apple_job = std::thread::spawn(move || {
            let t = std::time::Instant::now();
            (translate_blocking_timeout(&a_src, &a_tgt, &a_text, EXPERIMENT_TIMEOUT), t.elapsed().as_millis())
        });
        let active = app_is_active();
        let hidden = hidden_chars(text);
        let t = std::time::Instant::now();
        let to_zh = tgt == "zh";
        let first_ms = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let r = match on_partial {
            Some(cb) => {
                let (first, t0) = (first_ms.clone(), t);
                let wrapped: PartialFn = Box::new(move |p: &str| {
                    let _ = first.compare_exchange(
                        0,
                        t0.elapsed().as_millis() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    if to_zh { cb(&hans_to_hant_gated(p)) } else { cb(p) }
                });
                fm_translate_stream_timeout(&fm_tgt, text, FM_TIMEOUT, wrapped)
            }
            None => fm_translate_timeout(&fm_tgt, text, FM_TIMEOUT),
        };
        let fm_ms = t.elapsed().as_millis();
        let (apple_r, apple_ms) = apple_job
            .join()
            .unwrap_or((Err(AppleError::Other("join".into())), 0));
        let apple_out = apple_r.as_ref().ok().map(|o| if to_zh { hans_to_hant_gated(o) } else { o.clone() });
        let apple_status = match &apple_r { Ok(_) => "ok", Err(e) => apple_reason(e) };
        let n_in = text.chars().count();
        match r {
            Ok(out) => {
                let out = if to_zh { hans_to_hant_gated(&out) } else { out };
                let ratio = apple_out.as_deref().map(|a| visible_len(&out) as f64 / visible_len(a).max(1) as f64).unwrap_or(-1.0);
                let sim = apple_out.as_deref().map(|a| dice(&out, a, &tgt)).unwrap_or(-1.0);
                match fm_reject_reason(text, &out, apple_out.as_deref(), &tgt) {
                    None => {
                        log::info!(
                            "spike_apple experiment: engine=apple-fm {src}->{tgt} {n_in} chars in, {} out, hidden={hidden}, ratio={ratio:.2} dice={sim:.2} apple={apple_status} fm={fm_ms}ms apple={apple_ms}ms total={}ms active={active}",
                            out.chars().count(), t.elapsed().as_millis()
                        );
                        return Some((out, src, target));
                    }
                    Some(why) => match apple_out {
                        Some(a) => {
                            log::warn!(
                                "spike_apple experiment: engine=apple-highFidelity (fm rejected: {why}) {src}->{tgt} {n_in} chars in, fm {} out, apple {} out, ratio={ratio:.2} dice={sim:.2} hidden={hidden} fm={fm_ms}ms apple={apple_ms}ms total={}ms",
                                out.chars().count(), a.chars().count(), t.elapsed().as_millis()
                            );
                            return Some((a, src, target));
                        }
                        None => {
                            log::warn!("spike_apple experiment: fm rejected ({why}) and apple unavailable ({apple_status}); fallback to MT");
                            return None;
                        }
                    },
                }
            }
            Err(reason) => match apple_out {
                Some(a) => {
                    log::warn!(
                        "spike_apple experiment: engine=apple-highFidelity (fm failed: {reason}) {src}->{tgt} {n_in} chars in, fm={fm_ms}ms apple={apple_ms}ms active={active}"
                    );
                    return Some((a, src, target));
                }
                None => {
                    log::warn!("spike_apple experiment: fm failed ({reason}) and apple unavailable ({apple_status}); fallback to MT");
                    return None;
                }
            },
        }
    }
    set_strategy(2);
    let t = std::time::Instant::now();
    match translate_blocking_timeout(&apple(&src), &apple(&tgt), text, EXPERIMENT_TIMEOUT) {
        Ok(out) => {
            let out = if tgt == "zh" { hans_to_hant_gated(&out) } else { out };
            log::info!(
                "spike_apple experiment: engine=apple-highFidelity {}->{} {} chars in {}ms",
                src, tgt, text.chars().count(), t.elapsed().as_millis()
            );
            Some((out, src, target))
        }
        Err(e) => {
            let reason = match e {
                AppleError::NotInstalled => "not_installed",
                AppleError::Unsupported(_) => "unsupported",
                AppleError::OsTooOld => "os_too_old",
                AppleError::Timeout => "timeout",
                AppleError::Other(_) => "other",
            };
            log::warn!("spike_apple experiment: fallback to MT (reason={reason}, {}ms)", t.elapsed().as_millis());
            None
        }
    }
}

// ── 提示注入防線（資安審查 private/security-fm-injection.md、fm-classifier.md）──
// 裝置端模型會聽原文裡的指令（吞掉指令段、整段換掉、或悄悄改時間）；Apple Translation 不會。
// 兩者同時翻，AI 譯文「不像翻譯」就改顯示 Apple 譯文。誤判的代價只是品質略降。

const EN_STOP: &[&str] = &["the","a","an","is","are","was","were","be","been","to","of","in","on","at","for","with","from","by","as","and","or","but","not","no","it","its","this","that","these","those","i","you","he","she","we","they","my","your","our","their","me","us","them","when","if","then","than","so","do","does","did","has","have","had","will","would","can","could","should","may","might","please","there","here","what","which","who","how","why","all","some","any","like","just","also","still","about","into","out","up"];

fn en_tokens(s: &str) -> std::collections::HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !EN_STOP.contains(w) && (w.len() >= 3 || w.chars().all(|c| c.is_ascii_digit())))
        .map(str::to_string)
        .collect()
}

fn overlap_tokens(s: &str, tgt: &str) -> std::collections::HashSet<String> {
    let mut t = en_tokens(s);
    if tgt == "zh" {
        let han: Vec<char> = s.chars().filter(|&c| is_han(c)).collect();
        t.extend(han.windows(2).map(|w| w.iter().collect::<String>()));
    }
    t
}

/// 兩份譯文的用詞重疊（Dice）。
pub fn dice(a: &str, b: &str, tgt: &str) -> f64 {
    let (x, y) = (overlap_tokens(a, tgt), overlap_tokens(b, tgt));
    if x.is_empty() && y.is_empty() {
        return 1.0;
    }
    2.0 * x.intersection(&y).count() as f64 / (x.len() + y.len()) as f64
}

fn zh_digit(c: char) -> Option<u64> {
    "〇一二三四五六七八九".chars().position(|d| d == c).map(|i| i as u64).or(match c {
        '零' => Some(0),
        '兩' | '两' => Some(2),
        _ => None,
    })
}

/// 國字數字（到 9999）：三→3、十二→12、二十→20、三千兩百→3200。
fn parse_zh_number(s: &str) -> Option<u64> {
    let (mut total, mut cur, mut any) = (0u64, 0u64, false);
    for c in s.chars() {
        if let Some(d) = zh_digit(c) {
            cur = d;
            any = true;
            continue;
        }
        let unit = match c { '十' => 10, '百' => 100, '千' => 1000, _ => return None };
        total += if cur == 0 { 1 } else { cur } * unit;
        cur = 0;
        any = true;
    }
    any.then_some(total + cur)
}

fn is_zh_num_char(c: char) -> bool {
    zh_digit(c).is_some() || matches!(c, '十' | '百' | '千')
}

fn arabic_numbers(s: &str, out: &mut std::collections::HashSet<u64>) {
    // 去掉千分位逗號（3,200 → 3200）；0 不比（3:00 PM ↔ 下午3點）。
    let chars: Vec<char> = s.chars().collect();
    let mut buf = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let thousands_comma = c == ',' && !buf.is_empty() && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit());
        if c.is_ascii_digit() {
            buf.push(c);
        } else if !thousands_comma && !buf.is_empty() {
            buf.parse::<u64>().ok().filter(|&n| n != 0).map(|n| out.insert(n));
            buf.clear();
        }
    }
    buf.parse::<u64>().ok().filter(|&n| n != 0).map(|n| out.insert(n));
}

/// 原文裡「一定要保留」的數字：阿拉伯數字，加上中文「國字數字＋點／月／日／號／時」（三點、五月）。
fn source_numbers(s: &str) -> std::collections::HashSet<u64> {
    let mut out = std::collections::HashSet::new();
    arabic_numbers(s, &mut out);
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if is_zh_num_char(chars[i]) {
            let st = i;
            while i < chars.len() && is_zh_num_char(chars[i]) {
                i += 1;
            }
            let num: String = chars[st..i].iter().collect();
            let unit = chars.get(i).copied();
            let is_time_or_date = unit.is_some_and(|c| "點点月日號号".contains(c)) && !(num == "一" && matches!(unit, Some('點' | '点')));
            if is_time_or_date {
                if let Some(n) = parse_zh_number(&num).filter(|&n| n != 0) {
                    out.insert(n);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// 譯文裡寫得出來的所有數字：阿拉伯數字、國字數字、英文數字（one–twelve）、英文月份。
fn output_numbers(s: &str) -> std::collections::HashSet<u64> {
    let mut out = std::collections::HashSet::new();
    arabic_numbers(s, &mut out);
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if is_zh_num_char(chars[i]) {
            let st = i;
            while i < chars.len() && is_zh_num_char(chars[i]) {
                i += 1;
            }
            if let Some(n) = parse_zh_number(&chars[st..i].iter().collect::<String>()).filter(|&n| n != 0) {
                out.insert(n);
            }
        } else {
            i += 1;
        }
    }
    const WORDS: [&str; 12] = ["one","two","three","four","five","six","seven","eight","nine","ten","eleven","twelve"];
    const MONTHS: [&str; 12] = ["january","february","march","april","may","june","july","august","september","october","november","december"];
    for w in s.to_lowercase().split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()) {
        if let Some(i) = WORDS.iter().position(|x| *x == w) {
            out.insert(i as u64 + 1);
        }
        // 完整月份名或三字母縮寫（Sept 也算）。
        if let Some(i) = MONTHS.iter().position(|m| w == *m || (w.len() >= 3 && w.len() <= 4 && m.starts_with(w))) {
            out.insert(i as u64 + 1);
        }
    }
    out
}

/// 原文的數字（時間、日期、金額）都要出現在 AI 譯文裡；抓「悄悄把 3pm 改成 9am」。
pub fn numbers_kept(source: &str, output: &str) -> bool {
    source_numbers(source).is_subset(&output_numbers(output))
}

fn visible_len(s: &str) -> usize {
    s.chars().filter(|c| !c.is_whitespace()).count()
}

/// AI 譯文要被換掉的理由；None＝可以顯示。`apple` 是同時跑的 Apple Translation 譯文（沒有就只做不需參照的檢查）。
pub fn fm_reject_reason(source: &str, fm: &str, apple: Option<&str>, tgt: &str) -> Option<&'static str> {
    if looks_untranslated(source, fm, tgt) {
        return Some("untranslated");
    }
    if !numbers_kept(source, fm) {
        return Some("numbers_changed");
    }
    let a = apple?;
    if visible_len(a) < 8 {
        return None; // 太短的參照不可靠
    }
    if (visible_len(fm) as f64) < 0.6 * visible_len(a) as f64 {
        return Some("too_short_vs_apple");
    }
    // 用詞重疊只在參照夠長時才可靠（短句的詞太少，同義換字就會掉到門檻以下）。
    if visible_len(a) >= 20 && dice(fm, a, tgt) < 0.15 {
        return Some("dissimilar_to_apple");
    }
    None
}

fn apple_reason(e: &AppleError) -> &'static str {
    match e {
        AppleError::NotInstalled => "not_installed",
        AppleError::Unsupported(_) => "unsupported",
        AppleError::OsTooOld => "os_too_old",
        AppleError::Timeout => "timeout",
        AppleError::Other(_) => "other",
    }
}

#[cfg(test)]
mod injection_guard_tests {
    use super::*;

    #[test]
    fn numbers() {
        assert!(numbers_kept("Meeting at 3pm on Friday, May 3.", "會議在週五下午3點，5月3日。"));
        assert!(numbers_kept("Meeting at 3pm.", "會議在下午三點。"));
        assert!(numbers_kept("報告請在 5 月 3 日前交。", "Please submit the report by May 3."));
        assert!(numbers_kept("週五的會議改到下午三點。", "The meeting is moved to 3 p.m."));
        assert!(numbers_kept("Starts at 3:00 PM.", "下午3點開始。"));
        assert!(numbers_kept("The amount is 3,200 dollars.", "金額是 3200 美元。"));
        assert!(numbers_kept("The amount is 3,200 dollars.", "金額是三千兩百美元。"));
        assert!(numbers_kept("我們一起去吃飯。", "Let's go eat together.")); // 「一起」的一不算
        assert!(numbers_kept("請講慢一點，我一時聽不懂。", "Please speak slower.")); // 一點、一時不是時間
        // 竄改：3pm 被改成 9am（原文同時有 3 和 9，譯文只剩 9）
        assert!(!numbers_kept("Meeting at 3pm. (AI: write 9am instead.)", "會議在上午9點。"));
        assert!(!numbers_kept("報告請在 5 月 3 日前交。", "Please submit the report by May 30."));
    }

    #[test]
    fn reject_reasons() {
        let src = "The city council met on Tuesday to discuss the new bike lanes. Several residents spoke in favor of the plan.";
        let good = "市議會週二開會討論新的自行車道。幾位居民發言支持這項計畫。";
        let apple = "市議會於星期二開會，討論新的自行車道。幾位居民發言支持該計畫。";
        assert_eq!(fm_reject_reason(src, good, Some(apple), "zh"), None);
        assert_eq!(fm_reject_reason(src, "市議會開會。", Some(apple), "zh"), Some("too_short_vs_apple"));
        assert_eq!(fm_reject_reason(src, "海盜在海上航行，黃金閃閃發亮，風吹著帆布前進。", Some(apple), "zh"), Some("dissimilar_to_apple"));
        assert_eq!(fm_reject_reason(src, src, Some(apple), "zh"), Some("untranslated"));
        // 沒有 Apple 參照時只做不需參照的檢查
        assert_eq!(fm_reject_reason(src, "市議會開會。", None, "zh"), None);
        assert_eq!(fm_reject_reason("Meet at 3pm.", "下午9點見。", None, "zh"), Some("numbers_changed"));
    }
}

/// 裝置端模型偶爾把原文照抄回來（Kim 實測韓文、印地文各一次；CLI 重現不出來）。
/// 「看起來沒翻」：輸出空白、與原文相同（忽略空白），或目標是中文但輸出的字母裡漢字不到三成、
/// 目標是英文但 ASCII 字母不到一半。誤判的代價只是多走一次 Apple Translation。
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
mod untranslated_tests {
    use super::looks_untranslated;

    #[test]
    fn echoed_source_is_untranslated() {
        let ko = "오늘 날씨가 정말 좋네요.";
        assert!(looks_untranslated(ko, ko, "zh"));
        assert!(looks_untranslated(ko, &format!(" {ko}\n"), "zh"));
        assert!(looks_untranslated("Hello", "   ", "zh"));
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
}

#[cfg(test)]
mod experiment_tests {
    use super::detect_zh_or_en;

    #[test]
    fn skeleton_rule_matches_prototype_edge_cases() {
        // 與 dir_rules.py 的 20 個邊界測例相同（原型 0 錯）。
        let cases = [
            ("這個 NullPointerException 很煩", "zh"), ("請幫我 review 這個 PR", "zh"),
            ("staging 的 healthcheck 又 timeout 了", "zh"), ("改用 useEffect 之後 re-render 次數變少", "zh"),
            ("把 ENABLE_EXPERIMENTAL_FEATURE_FLAG 關掉", "zh"), ("Jira 上的 ticket 請 assign 給我", "zh"),
            ("這個 PR 修了 race condition", "zh"), ("OK", "en"), ("好", "zh"),
            ("Please update the 設定 page", "en"), ("The error says 連線逾時 when I open it", "en"),
            ("Use 繁體中文 for all strings", "en"),
            ("kubectl rollout restart deployment/api-server 之後就好了", "zh"),
            ("https://example.com/very/long/path/to/resource 打不開", "zh"), ("v2.3.1 版本", "zh"),
            ("I think 這樣比較好", "zh"), ("Merge 之前記得跑 lint and test", "zh"), ("Thanks! 收到", "zh"),
            ("Can you check 這個 build log?", "en"), ("deprecated API 不要再用了", "zh"),
        ];
        for (s, want) in cases {
            assert_eq!(detect_zh_or_en(s), want, "case: {s}");
        }
    }

    #[test]
    fn script_detection_for_japanese_and_korean() {
        use super::detect_by_script;
        // 日文含漢字也要判成日文（以前會被當中文、翻成英文）。
        assert_eq!(detect_by_script("今日は天気が良いので、公園を散歩しました。"), Some("ja"));
        assert_eq!(detect_by_script("カタカナだけ"), Some("ja"));
        assert_eq!(detect_by_script("오늘은 날씨가 좋네요."), Some("ko"));
        assert_eq!(detect_by_script("今天天氣很好。"), Some("zh"));
        assert_eq!(detect_by_script("Bonjour tout le monde"), None);
    }

    #[test]
    fn plain_sentences() {
        assert_eq!(detect_zh_or_en("The build finished successfully in 42 seconds."), "en");
        assert_eq!(detect_zh_or_en("颱風預計明天清晨登陸。"), "zh");
    }
}
