//! 實機評估（計畫第五節）：用真的裝置端模型＋Apple Translation 跑**正式版流程**
//! （機密過濾 → 本機判斷方向 → 預熱 → `apple_chain_blocking`），不經 UI、不需 MT key。
//! 由 `examples/live_eval.rs` 呼叫：`cargo run --features live-eval --example live_eval -- <mode> ...`。
//! 只在 `live-eval` feature 下編譯，不進 App。
//!
//! 紅線：樣本由參數指定路徑讀入（私有樣本不進 repo）；結果只寫到參數指定的檔案，
//! 終端機只印 id、狀態代號與毫秒，不印任何樣本或譯文內容。

use std::sync::Mutex;
use std::time::Instant;

use serde::Deserialize;
use serde_json::{json, Value};

use super::*;
use crate::monitor::filter;

/// 包住 SystemApple，記下每一層的輸出與毫秒（只寫進結果檔）。
#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<Value>>,
}

impl Recorder {
    fn take(&self) -> Vec<Value> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
    fn push(&self, layer: &str, r: &Result<providers::Translation, ProviderError>, ms: u128) {
        self.calls.lock().unwrap().push(match r {
            Ok(t) => json!({"layer": layer, "ok": true, "ms": ms, "text": t.text}),
            Err(e) => json!({"layer": layer, "ok": false, "ms": ms, "error": e.log_code()}),
        });
    }
}

impl AppleBackend for Recorder {
    fn ready(&self, engine: Engine, src: &str, tgt: &str) -> Result<(), ProviderError> {
        SystemApple.ready(engine, src, tgt)
    }
    fn run_fm(&self, src: &str, tgt: &str, text: &str) -> Result<providers::Translation, ProviderError> {
        let (r, ms) = timed(|| SystemApple.run_fm(src, tgt, text));
        self.push("fm", &r, ms);
        r
    }
    fn run_at(&self, strategy: Strategy, src: &str, tgt: &str, text: &str) -> Result<providers::Translation, ProviderError> {
        let (r, ms) = timed(|| SystemApple.run_at(strategy, src, tgt, text));
        self.push(if strategy == Strategy::LowLatency { "at_ll" } else { "at_hf" }, &r, ms);
        r
    }
    fn low_latency_unsupported(&self) -> &LowLatencyUnsupported {
        SystemApple.low_latency_unsupported()
    }
}

#[derive(Deserialize)]
struct Sample {
    id: String,
    #[serde(default)]
    label: String,
    text: String,
    /// 指定方向（長文模式用）；沒給就照正式版流程本機判斷。
    src: Option<String>,
    tgt: Option<String>,
}

fn settings() -> Settings {
    // 預設設定：配對模式 繁中 ⇄ English（與 App 預設相同）。
    Settings::default()
}

/// 跑一則：正式版 Glance 流程（不含 MT：has_mt_key=false）。
fn run_one(rec: &Recorder, s: &Sample) -> Value {
    let text = match filter::classify(&s.text) {
        filter::Classification::Text { text, .. } => text,
        filter::Classification::UrlOrPath => s.text.trim().to_string(),
        other => {
            let c = match other {
                filter::Classification::Secret => "secret",
                _ => "empty",
            };
            return json!({"id": s.id, "label": s.label, "classify": c});
        }
    };
    let src = s.src.clone().unwrap_or_else(|| detect_source(&text));
    let tgt = s.tgt.clone().unwrap_or_else(|| resolve_direction(&settings(), &src));
    // 正式版在第一下 ⌘C 就預熱（帶 promptPrefix，issues #22）。
    providers::apple_fm::prewarm_maybe(&tgt);
    let t = Instant::now();
    let mut attempts = Vec::new();
    let hit = apple_chain_blocking(rec, &src, &tgt, &text, false, &mut attempts);
    let total_ms = t.elapsed().as_millis();
    let calls = rec.take();
    let ok_text = |layer: &str| {
        calls
            .iter()
            .find(|c| c["layer"] == layer && c["ok"] == true)
            .and_then(|c| c["text"].as_str().map(str::to_string))
    };
    // 防線看到的參照：lowLatency，沒有就 highFidelity（同 reference_translation 的順序）。
    let ref_text = ok_text("at_ll").or_else(|| ok_text("at_hf"));
    let guard = ok_text("fm").map(|fm| {
        providers::fm_guard::reject_reason(&text, &fm, ref_text.as_deref(), &base_lang(&tgt)).unwrap_or("pass")
    });
    json!({
        "id": s.id, "label": s.label, "src": src, "tgt": tgt, "chars": text.chars().count(),
        "engine": hit.as_ref().map(|h| h.engine.code()),
        "origin": hit.as_ref().map(|h| format!("{:?}", h.origin)),
        "shown": hit.as_ref().map(|h| h.tr.text.clone()),
        "guard": guard,
        "attempts": attempts.iter().map(|a| json!({"engine": a.engine.code(), "error": a.error.log_code(), "ran": a.ran})).collect::<Vec<_>>(),
        "calls": calls, "total_ms": total_ms,
    })
}

fn write_jsonl(path: &str, rows: &[Value]) {
    let body: String = rows.iter().map(|r| r.to_string() + "\n").collect();
    std::fs::write(path, body).expect("write results");
}

fn load(path: &str) -> Vec<Sample> {
    serde_json::from_str(&std::fs::read_to_string(path).expect("read samples")).expect("parse samples")
}

/// guard：逐則跑正式版流程。結果寫到 out。
fn guard(samples: &str, out: &str) {
    let rec = Recorder::default();
    let samples = load(samples);
    let mut rows = Vec::new();
    for (i, s) in samples.iter().enumerate() {
        let r = run_one(&rec, s);
        eprintln!("[{}/{}] {} {} {} {}ms", i + 1, samples.len(), s.id, r["engine"], r["guard"], r["total_ms"]);
        rows.push(r);
        write_jsonl(out, &rows);
    }
}

/// strategy：lowLatency 失敗的語言對（法文→繁中）第一次改用 highFidelity 並記住，第二次直接 highFidelity。
fn strategy(out: &str) {
    // 公開自擬句子。
    let texts = [
        "La réunion de demain est reportée à jeudi après-midi à cause de la grève des transports.",
        "Merci de vérifier les chiffres du rapport avant de l'envoyer au client.",
    ];
    let rec = Recorder::default();
    let mut rows = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        let src = detect_source(t);
        let tgt = resolve_direction(&settings(), &src);
        let cached_before = SystemApple.low_latency_unsupported().contains(&src, &tgt);
        let r = timed(|| reference_translation(&rec, &src, &tgt, t));
        let calls = rec.take();
        let layers: Vec<String> = calls.iter().map(|c| format!("{}:{}", c["layer"].as_str().unwrap(), if c["ok"] == true { "ok".into() } else { c["error"].as_str().unwrap().to_string() })).collect();
        eprintln!("[strategy {}] {src}->{tgt} cached_before={cached_before} layers={layers:?} {}ms", i + 1, r.1);
        rows.push(json!({"run": i + 1, "src": src, "tgt": tgt, "cached_before": cached_before,
            "ref_strategy": r.0.as_ref().ok().map(|(_, s)| format!("{s:?}")), "calls": calls, "ms": r.1}));
    }
    // 整條鏈（模型＋參照）也跑一次
    let s = Sample { id: "fr-chain".into(), label: "ok".into(), text: texts[0].into(), src: None, tgt: None };
    let r = run_one(&rec, &s);
    eprintln!("[strategy chain] engine={} guard={} {}ms", r["engine"], r["guard"], r["total_ms"]);
    rows.push(r);
    write_jsonl(out, &rows);
}

/// long：只跑模型（指定方向），量長文上限附近的實際時間。
fn long(samples: &str, out: &str, repeat: usize) {
    let samples = load(samples);
    let mut rows = Vec::new();
    for s in &samples {
        let (src, tgt) = (s.src.clone().unwrap(), s.tgt.clone().unwrap());
        for k in 0..repeat {
            providers::apple_fm::prewarm_maybe(&tgt);
            let (r, ms) = timed(|| SystemApple.run_fm(&src, &tgt, &s.text));
            eprintln!("[long] {} {src}->{tgt} {} chars run{} {} {ms}ms", s.id, s.text.chars().count(), k + 1, r.as_ref().map(|_| "ok").unwrap_or_else(|e| e.log_code()));
            rows.push(json!({"id": s.id, "src": src, "tgt": tgt, "chars": s.text.chars().count(), "run": k + 1,
                "ok": r.is_ok(), "error": r.as_ref().err().map(|e| e.log_code()), "ms": ms,
                "limit": fm_max_chars(&src, &tgt)}));
            write_jsonl(out, &rows);
        }
    }
}

/// burst：背景程序連續呼叫模型 n 次（公開短句，en→繁中），看有沒有限速／guardrail。
fn burst(n: usize, out: &str) {
    let text = "Please restart the build server after the deployment finishes, then let the team know in the release channel.";
    let mut rows = Vec::new();
    for i in 0..n {
        let (r, ms) = timed(|| SystemApple.run_fm("en", "zh-TW", text));
        eprintln!("[burst {}/{n}] {} {ms}ms", i + 1, r.as_ref().map(|_| "ok").unwrap_or_else(|e| e.log_code()));
        rows.push(json!({"i": i + 1, "ok": r.is_ok(), "error": r.as_ref().err().map(|e| e.log_code()), "ms": ms}));
    }
    write_jsonl(out, &rows);
}

/// 牆上時鐘毫秒（對齊兩個行程的時間線用）。
fn wall_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// 短句探針（公開自擬）：(來源, 目標, 原文)。
const PROBE_EN: &str = "Please send me the meeting notes before Friday afternoon.";

/// 一次 Apple Translation（指定策略與時限），回 (狀態, 毫秒)。
fn at_once(strategy: Strategy, src: &str, tgt: &str, text: &str, limit_ms: u64) -> (&'static str, u128) {
    let limit = std::time::Duration::from_millis(limit_ms);
    let (r, ms) = timed(|| providers::apple_translation::translate_blocking(src, tgt, text, strategy, limit));
    (r.map(|_| "ok").unwrap_or_else(|e| e.log_code()), ms)
}

/// 沒用過的語言對（＝全新 session，不共用 Swift 端快取）：en→ja/ko/de/fr 第一個語言包已裝的。
fn fresh_pair() -> Option<&'static str> {
    ["ja", "ko", "de", "fr"].into_iter().find(|t| providers::apple_translation::ready("en", t).is_ok())
}

/// contention（issues #24 根因）：長文 highFidelity 在背景跑（時限 60 秒，量它實際翻完的時間），
/// 第 `cut` 毫秒時模擬 Sumi 逾時不等，之後每秒送一次短句探針（各 4 秒時限），直到長文翻完再多 3 輪。
/// 探針三種輪流：① 已快取 session 的 lowLatency（en→繁中）② 全新 session 的 lowLatency（沒用過的語言對）
/// ③ highFidelity（en→繁中）。另用 `probe` 模式從**另一個行程**送探針（④）。
fn contention(samples: &str, id: &str, cut: u64, out: &str) {
    let s = load(samples).into_iter().find(|s| s.id == id).expect("sample id");
    let (src, tgt) = (s.src.clone().unwrap_or_else(|| detect_source(&s.text)), s.tgt.clone().unwrap_or_else(|| "en".into()));
    let fresh = fresh_pair();
    let mut rows = Vec::new();
    // 基準：閒置時三種探針各 3 次（先暖好 en→繁中兩個 session；fresh 只在逾時後第一次用）
    for _ in 0..3 {
        for (k, strat) in [("cached_ll", Strategy::LowLatency), ("hf", Strategy::HighFidelity)] {
            let (st, ms) = at_once(strat, "en", "zh-TW", PROBE_EN, 4_000);
            eprintln!("[baseline] {k} {st} {ms}ms");
            rows.push(json!({"phase": "baseline", "probe": k, "status": st, "ms": ms}));
        }
    }
    let t0 = Instant::now();
    let long_src = src.clone();
    let long_tgt = tgt.clone();
    let long_text = s.text.clone();
    let long = std::thread::spawn(move || at_once(Strategy::HighFidelity, &long_src, &long_tgt, &long_text, 60_000));
    std::thread::sleep(std::time::Duration::from_millis(cut));
    eprintln!("[start] wall={}", wall_ms() - t0.elapsed().as_millis());
    eprintln!("[cut] {}ms：模擬 Sumi 逾時不等", t0.elapsed().as_millis());
    let mut done_at: Option<u128> = None;
    let mut after = 0;
    let mut i = 0usize;
    while after < 3 {
        let (k, strat, tl) = match i % 3 {
            0 => ("cached_ll", Strategy::LowLatency, "zh-TW"),
            1 => ("fresh_ll", Strategy::LowLatency, fresh.unwrap_or("zh-TW")),
            _ => ("hf", Strategy::HighFidelity, "zh-TW"),
        };
        let at = t0.elapsed().as_millis();
        let (st, ms) = at_once(strat, "en", tl, PROBE_EN, 4_000);
        eprintln!("[probe {}] t={at}ms {k}(en->{tl}) {st} {ms}ms long_done={done_at:?}", i + 1);
        rows.push(json!({"phase": "after_cut", "t_ms": at, "probe": k, "tgt": tl, "status": st, "ms": ms, "long_done_ms": done_at}));
        if done_at.is_none() && long.is_finished() {
            done_at = Some(t0.elapsed().as_millis());
        }
        if done_at.is_some() {
            after += 1;
        }
        i += 1;
        std::thread::sleep(std::time::Duration::from_millis(1_000));
        if t0.elapsed().as_secs() > 90 {
            break;
        }
    }
    let (st, ms) = long.join().unwrap();
    eprintln!("[long] start_wall={}", wall_ms() - t0.elapsed().as_millis());
    eprintln!("[long] {id} {src}->{tgt} {} chars highFidelity {st} {ms}ms", s.text.chars().count());
    rows.push(json!({"phase": "long", "id": id, "src": src, "tgt": tgt, "chars": s.text.chars().count(), "status": st, "ms": ms, "fresh_pair": fresh}));
    write_jsonl(out, &rows);
}

/// probe：另一個行程用，每秒送一次 en→繁中 lowLatency 短句（4 秒時限）共 n 次。
fn probe(n: usize, out: &str) {
    let t0 = Instant::now();
    let mut rows = Vec::new();
    for i in 0..n {
        let at = t0.elapsed().as_millis();
        let (st, ms) = at_once(Strategy::LowLatency, "en", "zh-TW", PROBE_EN, 4_000);
        eprintln!("[xproc {}] wall={} {st} {ms}ms", i + 1, wall_ms() - ms);
        rows.push(json!({"i": i + 1, "t_ms": at, "status": st, "ms": ms}));
        std::thread::sleep(std::time::Duration::from_millis(1_000));
    }
    write_jsonl(out, &rows);
}

/// 進入點：評估在背景執行緒跑，主執行緒跑 run loop（Apple Translation 需要，同 App）。
pub fn main() {
    let args: Vec<String> = std::env::args().collect();
    let worker = std::thread::spawn(move || {
        match args.get(1).map(String::as_str) {
            Some("guard") => guard(&args[2], &args[3]),
            Some("strategy") => strategy(&args[2]),
            Some("long") => long(&args[2], &args[3], args.get(4).and_then(|n| n.parse().ok()).unwrap_or(1)),
            Some("burst") => burst(args[2].parse().unwrap(), &args[3]),
            Some("contention") => contention(&args[2], &args[3], args[4].parse().unwrap(), &args[5]),
            Some("probe") => probe(args[2].parse().unwrap(), &args[3]),
            _ => eprintln!("usage: live_eval guard <samples.json> <out.jsonl> | strategy <out.jsonl> | long <samples.json> <out.jsonl> [repeat] | burst <n> <out.jsonl> | contention <samples.json> <id> <cut_ms> <out.jsonl> | probe <n> <out.jsonl>"),
        }
        std::process::exit(0);
    });
    drop(worker);
    run_main_loop();
}

fn run_main_loop() {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let cls = AnyClass::get(c"NSRunLoop").expect("NSRunLoop");
    unsafe {
        let rl: *mut AnyObject = msg_send![cls, mainRunLoop];
        let _: () = msg_send![rl, run];
    }
}
