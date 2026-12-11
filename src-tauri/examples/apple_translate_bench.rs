//! Spike bench（spike/apple-translation）：Apple Translation 延遲量測 + 三欄盲評表。
//!
//! 用法（在 src-tauri/ 下）：
//!   cargo run --release --example apple_translate_bench -- status
//!   cargo run --release --example apple_translate_bench -- show    <samples.txt>
//!   cargo run --release --example apple_translate_bench -- latency <samples.txt> <out_dir>
//!   cargo run --release --example apple_translate_bench -- blind   <samples.txt> <out_dir>
//!   cargo run --release --example apple_translate_bench -- long    <long-samples.txt> <out_dir>
//!
//! samples.txt：每段以單獨一行 `---` 分隔。
//! 方向：預設以 CJK 比例判斷（>20% 視為 zh-Hant→en，否則 en→zh-Hant）；
//! 中英混雜等要強制方向時，該段第一行寫 `@zh-Hant>en` 或 `@en>zh-Hant`（這行不送翻譯）。
//! Apple 輸出一律套 Hans-Hant 後處理（Foundation StringTransform）。
//! 紅線：只寫到 out_dir 檔案，不 log 原文。

use std::fmt::Write as _;
use std::time::Instant;

use sumi_lib::spike_apple as apple;

struct Sample {
    text: String,
    src: &'static str,
    tgt: &'static str,
    forced: bool,
}

fn load(path: &str) -> Vec<Sample> {
    std::fs::read_to_string(path)
        .expect("read samples")
        .replace("\r\n", "\n")
        .split("\n---\n")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|raw| {
            let (first, rest) = raw.split_once('\n').unwrap_or((raw, ""));
            match first.trim() {
                "@zh-Hant>en" => Sample { text: rest.trim().into(), src: "zh-Hant", tgt: "en", forced: true },
                "@en>zh-Hant" => Sample { text: rest.trim().into(), src: "en", tgt: "zh-Hant", forced: true },
                _ => {
                    let (src, tgt) = pair(raw);
                    Sample { text: raw.into(), src, tgt, forced: false }
                }
            }
        })
        .collect()
}

fn pair(text: &str) -> (&'static str, &'static str) {
    let total = text.chars().filter(|c| !c.is_whitespace()).count().max(1);
    let cjk = text
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c) || ('\u{3400}'..='\u{4dbf}').contains(c))
        .count();
    if cjk * 5 > total { ("zh-Hant", "en") } else { ("en", "zh-Hant") }
}

fn dir(s: &Sample) -> String {
    format!("{}→{}{}", s.src, s.tgt, if s.forced { "（指定）" } else { "" })
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((p / 100.0) * (v.len() as f64 - 1.0)).round() as usize]
}

/// Apple 翻譯 + Hans-Hant 後處理。回傳（最終譯文, 後處理是否改動）。
fn apple_final(s: &Sample) -> Result<(String, bool), apple::AppleError> {
    apple_final_zh(s, "zh-Hant")
}

/// 同 apple_final，但把中文代碼換成 `zh`（例如 zh-TW）。
fn apple_final_zh(s: &Sample, zh: &str) -> Result<(String, bool), apple::AppleError> {
    let code = |c: &'static str| if c == "zh-Hant" { zh } else { c };
    let raw = apple::translate_blocking(code(s.src), code(s.tgt), &s.text)?;
    let fixed = apple::hans_to_hant(&raw);
    let changed = fixed != raw;
    Ok((fixed, changed))
}

const STRATEGIES: [(&str, i32); 2] = [("Apple 低延遲（lowLatency）", 1), ("Apple 高品質（highFidelity）", 2)];

fn latency(samples: &[Sample], out: &str) {
    let mut md = format!(
        "# Apple Translation 延遲（{} 段）\n\n策略切換生效：{}。時間含 Hans-Hant 後處理。熱路徑 = 同一 session 連翻 3 次的中位數。\n\n",
        samples.len(),
        apple::strategy_supported()
    );
    for (name, v) in STRATEGIES {
        apple::set_strategy(v);
        let _ = apple::translate_blocking("en", "zh-Hant", "warm up");
        let _ = apple::translate_blocking("zh-Hant", "en", "暖機");
        let _ = writeln!(md, "## {name}\n\n| # | 方向 | 字元數 | 新 session ms | 熱路徑 ms | <800ms |\n|---|---|---|---|---|---|");
        let (mut cold, mut warm) = (vec![], vec![]);
        for (i, s) in samples.iter().enumerate() {
            apple::reset_sessions();
            let t = Instant::now();
            if let Err(e) = apple_final(s) {
                let _ = writeln!(md, "| {} | {} | {} | ERROR {e:?} | | |", i + 1, dir(s), s.text.chars().count());
                continue;
            }
            let c = ms(t);
            let w: Vec<f64> = (0..3)
                .map(|_| {
                    let t = Instant::now();
                    let _ = apple_final(s);
                    ms(t)
                })
                .collect();
            let wm = pct(&w, 50.0);
            cold.push(c);
            warm.push(wm);
            let _ = writeln!(md, "| {} | {} | {} | {c:.0} | {wm:.0} | {} |", i + 1, dir(s), s.text.chars().count(), if wm < 800.0 { "✅" } else { "❌" });
        }
        if !warm.is_empty() {
            let ok = warm.iter().filter(|v| **v < 800.0).count();
            let _ = writeln!(md, "\n- 熱路徑：p50 {:.0} · p90 {:.0} · max {:.0} ms · {ok}/{} 段 <800ms", pct(&warm, 50.0), pct(&warm, 90.0), pct(&warm, 100.0), warm.len());
            let _ = writeln!(md, "- 新 session：p50 {:.0} · p90 {:.0} · max {:.0} ms\n", pct(&cold, 50.0), pct(&cold, 90.0), pct(&cold, 100.0));
        }
    }
    std::fs::create_dir_all(out).unwrap();
    std::fs::write(format!("{out}/latency.md"), md).unwrap();
    eprintln!("wrote {out}/latency.md");
}

/// 固定種子的 3 元素排列（可重現，但盲評表上不顯示）。
fn perm(i: usize) -> [usize; 3] {
    const P: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    // SUMI_BLIND_SEED：評分者看過舊對照時，用隨機種子重新洗牌（未設定 = 舊排列）。
    let seed: u64 = std::env::var("SUMI_BLIND_SEED").ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let x = ((i as u64 + 1) ^ seed).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    P[((x >> 33) % 6) as usize]
}

/// n 元素洗牌（Fisher–Yates，種子 = 段號 ^ SUMI_BLIND_SEED）。
fn shuffle_n(i: usize, n: usize) -> Vec<usize> {
    let seed: u64 = std::env::var("SUMI_BLIND_SEED").ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let mut x = ((i as u64 + 1) ^ seed).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut v: Vec<usize> = (0..n).collect();
    for k in (1..n).rev() {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        v.swap(k, ((x >> 33) % (k as u64 + 1)) as usize);
    }
    v
}

/// 五欄盲評：Apple 兩種模式 × 中文代碼 zh-Hant／zh-TW，加上 Google。
fn blind5(samples: &[Sample], out: &str) {
    let apple_cols: [(&str, i32, &str); 4] = [
        ("Apple 低延遲 · zh-Hant", 1, "zh-Hant"),
        ("Apple 高品質 · zh-Hant", 2, "zh-Hant"),
        ("Apple 低延遲 · zh-TW", 1, "zh-TW"),
        ("Apple 高品質 · zh-TW", 2, "zh-TW"),
    ];
    let mut cols: Vec<Vec<String>> = vec![vec![]; 5];
    for (k, (_, strat, zh)) in apple_cols.iter().enumerate() {
        apple::set_strategy(*strat);
        for s in samples {
            cols[k].push(match apple_final_zh(s, zh) {
                Ok((t, _)) => t,
                Err(e) => format!("（翻譯失敗：{e:?}）"),
            });
        }
    }
    for s in samples {
        let g_tgt = if s.tgt == "zh-Hant" { "zh-TW" } else { "en" };
        cols[4].push(apple::google_for_bench(&s.text, g_tgt).unwrap_or_else(|e| format!("（翻譯失敗：{e}）")));
    }
    let names: Vec<&str> = apple_cols.iter().map(|c| c.0).chain(["Google"]).collect();
    let labels = ["A", "B", "C", "D", "E"];
    let mut md = String::from("# 盲評表（五欄，A–E 順序每段隨機）\n\n");
    let mut key = String::from("# 解盲對照（評完再開）\n\n| # | 方向 | A | B | C | D | E |\n|---|---|---|---|---|---|---|\n");
    for (i, s) in samples.iter().enumerate() {
        let p = shuffle_n(i, 5);
        let _ = write!(md, "## {}\n\n**原文**\n\n```\n{}\n```\n\n", i + 1, s.text);
        for (slot, &eng) in p.iter().enumerate() {
            let _ = write!(md, "**{}**\n\n```\n{}\n```\n\n", labels[slot], cols[eng][i]);
        }
        md.push_str("---\n\n");
        let _ = writeln!(key, "| {} | {} | {} |", i + 1, dir(s), p.iter().map(|&e| names[e]).collect::<Vec<_>>().join(" | "));
    }
    std::fs::create_dir_all(out).unwrap();
    std::fs::write(format!("{out}/blind.md"), md).unwrap();
    std::fs::write(format!("{out}/blind-key.md"), key).unwrap();
    eprintln!("wrote {out}/blind.md and {out}/blind-key.md");
}

fn blind(samples: &[Sample], out: &str) {
    // 先跑完各引擎再排版，避免策略切來切去。
    let mut cols: Vec<Vec<String>> = vec![vec![], vec![], vec![]];
    let mut hant_changed: Vec<Vec<bool>> = vec![vec![], vec![]];
    for (k, (_, v)) in STRATEGIES.iter().enumerate() {
        apple::set_strategy(*v);
        for s in samples {
            match apple_final(s) {
                Ok((t, ch)) => {
                    cols[k].push(t);
                    hant_changed[k].push(ch);
                }
                Err(e) => {
                    cols[k].push(format!("（翻譯失敗：{e:?}）"));
                    hant_changed[k].push(false);
                }
            }
        }
    }
    for s in samples {
        let g_tgt = if s.tgt == "zh-Hant" { "zh-TW" } else { "en" };
        cols[2].push(apple::google_for_bench(&s.text, g_tgt).unwrap_or_else(|e| format!("（翻譯失敗：{e}）")));
    }
    let names = [STRATEGIES[0].0, STRATEGIES[1].0, "Google"];
    let labels = ["A", "B", "C"];

    let mut md = String::from("# 盲評表（三個引擎，A/B/C 順序每段隨機）\n\n每段請給 A、B、C 各 1–5 分，或排名。\n\n");
    let mut key = String::from("# 解盲對照（評完再開）\n\n| # | 方向 | A | B | C | Hans-Hant 有改動 |\n|---|---|---|---|---|---|\n");
    for (i, s) in samples.iter().enumerate() {
        let p = perm(i);
        let _ = write!(md, "## {}\n\n**原文**\n\n```\n{}\n```\n\n", i + 1, s.text);
        for (slot, &eng) in p.iter().enumerate() {
            let _ = write!(md, "**{}**\n\n```\n{}\n```\n\n", labels[slot], cols[eng][i]);
        }
        md.push_str("評分：A __ / B __ / C __　備註：\n\n---\n\n");
        let changed: Vec<&str> = (0..2).filter(|&k| hant_changed[k][i]).map(|k| if k == 0 { "低延遲" } else { "高品質" }).collect();
        let _ = writeln!(key, "| {} | {} | {} | {} | {} | {} |", i + 1, dir(s), names[p[0]], names[p[1]], names[p[2]], if changed.is_empty() { "—".into() } else { changed.join("、") });
    }
    std::fs::create_dir_all(out).unwrap();
    std::fs::write(format!("{out}/blind.md"), md).unwrap();
    std::fs::write(format!("{out}/blind-key.md"), key).unwrap();
    eprintln!("wrote {out}/blind.md and {out}/blind-key.md");
}

struct Long {
    label: String,
    src: &'static str,
    tgt: &'static str,
    text: String,
}

/// long-samples.txt：段以單獨一行 `---` 分隔；第一段 `@meta` 是說明（略過）；
/// 其餘每段第一行 `@en>zh-Hant @en-500` 指定方向與標籤，段內空行代表段落。
fn load_long(path: &str) -> Vec<Long> {
    std::fs::read_to_string(path)
        .expect("read long samples")
        .replace("\r\n", "\n")
        .split("\n---\n")
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("@meta"))
        .map(|raw| {
            let (first, rest) = raw.split_once('\n').expect("header line");
            let mut it = first.split_whitespace();
            let (src, tgt) = match it.next() {
                Some("@en>zh-Hant") => ("en", "zh-Hant"),
                Some("@zh-Hant>en") => ("zh-Hant", "en"),
                other => panic!("bad direction {other:?}"),
            };
            let label = it.next().expect("label").trim_start_matches('@').to_string();
            Long { label, src, tgt, text: rest.trim().to_string() }
        })
        .collect()
}

const LONG_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

/// 一次翻譯（含 Hans-Hant），60 秒上限。回傳（結果, ms）。
fn long_once(src: &str, tgt: &str, text: &str) -> (Result<String, apple::AppleError>, f64) {
    let t = Instant::now();
    let r = apple::translate_blocking_timeout(src, tgt, text, LONG_LIMIT).map(|raw| apple::hans_to_hant(&raw));
    (r, ms(t))
}

fn kind(r: &Result<String, apple::AppleError>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(apple::AppleError::Timeout) => "timeout".into(),
        Err(e) => format!("err {e:?}"),
    }
}

fn paras(t: &str) -> Vec<&str> {
    t.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// 長文量測：每段 × 兩種策略，暖機 1 次 + 熱路徑 3 次；2000 字以上再做切段對照；
/// 最後用 en-4000 重複 2、4 倍做一次長度上限探測。譯文寫到 out_dir/long/（供簡體殘留檢查）。
/// 只在 stderr 印段號、標籤與進度，不印任何文字內容。
fn long(samples: &[Long], out: &str) {
    let dir = format!("{out}/long");
    std::fs::create_dir_all(&dir).unwrap();
    let mut md = format!(
        "# Apple Translation 長文量測\n\n策略切換生效：{}。時間含 Hans-Hant 後處理，單次上限 60 秒。\n\n## 整段一次翻\n\n| 標籤 | 方向 | 模式 | 原文字元 | 原文段落／換行 | 暖機 ms | 熱路徑 3 次 ms | p50 | 狀態 | 譯文字元 | 比例 | 譯文段落／換行 |\n|---|---|---|---|---|---|---|---|---|---|---|---|\n",
        apple::strategy_supported()
    );
    let mut split_md = String::from("\n## 切段對照（按空行切段，依序逐段翻）\n\n| 標籤 | 模式 | 段數 | 第一段出來 ms（3 次） | 全部加總 ms（3 次） | 中位數 第一段／加總 | 整段一次翻 p50 | 狀態 | 切段譯文字元 |\n|---|---|---|---|---|---|---|---|---|\n");
    for (name, v) in STRATEGIES {
        apple::set_strategy(v);
        let mode = if v == 1 { "low" } else { "high" };
        for (i, s) in samples.iter().enumerate() {
            eprintln!("long: #{} {} {mode} whole", i + 1, s.label);
            let (wr, wms) = long_once(s.src, s.tgt, &s.text);
            let mut runs = vec![];
            let mut kinds = vec![kind(&wr)];
            let mut last_ok: Option<String> = wr.ok();
            for _ in 0..3 {
                let (r, m) = long_once(s.src, s.tgt, &s.text);
                kinds.push(kind(&r));
                runs.push(m);
                if let Ok(t) = r {
                    last_ok = Some(t);
                }
            }
            let p50 = pct(&runs, 50.0);
            let n_src = s.text.chars().count();
            let (n_out, ratio, ps) = match &last_ok {
                Some(t) => {
                    std::fs::write(format!("{dir}/{}-{mode}.txt", s.label), t).unwrap();
                    let n = t.chars().count();
                    (n.to_string(), format!("{:.2}", n as f64 / n_src as f64), format!("{}／{}", paras(t).len(), t.matches('\n').count()))
                }
                None => ("—".into(), "—".into(), "—".into()),
            };
            kinds.dedup();
            let _ = writeln!(
                md,
                "| {} | {}→{} | {name} | {n_src} | {}／{} | {wms:.0} | {} | {p50:.0} | {} | {n_out} | {ratio} | {ps} |",
                s.label, s.src, s.tgt, paras(&s.text).len(), s.text.matches('\n').count(),
                runs.iter().map(|m| format!("{m:.0}")).collect::<Vec<_>>().join(" / "),
                kinds.join("、")
            );

            if n_src < 1800 {
                continue;
            }
            let ps_src = paras(&s.text);
            let (mut firsts, mut totals, mut skinds) = (vec![], vec![], vec![]);
            let mut joined = String::new();
            for _ in 0..3 {
                eprintln!("long: #{} {} {mode} split", i + 1, s.label);
                let t0 = Instant::now();
                let mut parts = vec![];
                for (k, p) in ps_src.iter().enumerate() {
                    let (r, _) = long_once(s.src, s.tgt, p);
                    if k == 0 {
                        firsts.push(ms(t0));
                    }
                    skinds.push(kind(&r));
                    parts.push(r.unwrap_or_default());
                }
                totals.push(ms(t0));
                joined = parts.join("\n\n");
            }
            std::fs::write(format!("{dir}/{}-{mode}-split.txt", s.label), &joined).unwrap();
            skinds.sort();
            skinds.dedup();
            let f = |v: &[f64]| v.iter().map(|m| format!("{m:.0}")).collect::<Vec<_>>().join(" / ");
            let _ = writeln!(
                split_md,
                "| {} | {name} | {} | {} | {} | {:.0}／{:.0} | {p50:.0} | {} | {} |",
                s.label, ps_src.len(), f(&firsts), f(&totals), pct(&firsts, 50.0), pct(&totals, 50.0), skinds.join("、"), joined.chars().count()
            );
        }
    }
    md.push_str(&split_md);

    // 長度上限探測：en-4000 重複 2、4 倍，各模式各 1 次。
    if let Some(base) = samples.iter().find(|s| s.label == "en-4000") {
        md.push_str("\n## 長度上限探測（en-4000 重複，各 1 次）\n\n| 模式 | 原文字元 | ms | 狀態 | 譯文字元 | 比例 |\n|---|---|---|---|---|---|\n");
        for (name, v) in STRATEGIES {
            apple::set_strategy(v);
            for rep in [2usize, 4] {
                eprintln!("long: probe x{rep} {name}");
                let text = vec![base.text.as_str(); rep].join("\n\n");
                let n_src = text.chars().count();
                let (r, m) = long_once(base.src, base.tgt, &text);
                let (n_out, ratio) = match &r {
                    Ok(t) => (t.chars().count().to_string(), format!("{:.2}", t.chars().count() as f64 / n_src as f64)),
                    Err(_) => ("—".into(), "—".into()),
                };
                let _ = writeln!(md, "| {name} | {n_src} | {m:.0} | {} | {n_out} | {ratio} |", kind(&r));
            }
        }
    }
    std::fs::write(format!("{out}/long.md"), md).unwrap();
    eprintln!("wrote {out}/long.md");
}

/// Translation framework 的部分回呼會排到 main queue；Tauri App 的主執行緒本來就跑 NSApp 事件迴圈，
/// bench 這種 CLI 必須自己讓主執行緒跑 run loop，工作放背景執行緒，否則會死鎖（實測）。
fn main() {
    use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop};
    let worker = std::thread::spawn(real_main);
    while !worker.is_finished() {
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, std::time::Duration::from_millis(20), true);
    }
    worker.join().unwrap();
}

fn real_main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("status") => {
            println!("strategy_supported: {}", apple::strategy_supported());
            for (s, t) in [("en", "zh-Hant"), ("zh-Hant", "en"), ("ja", "zh-Hant"), ("ko", "zh-Hant"), ("fr", "zh-Hant"), ("es", "zh-Hant"), ("de", "zh-Hant"), ("en", "xx")] {
                println!("{s}->{t}: {:?}", apple::status(s, t));
            }
        }
        Some("show") => {
            for (name, v) in STRATEGIES {
                apple::set_strategy(v);
                println!("===== {name}");
                for s in load(&a[2]) {
                    match apple_final(&s) {
                        Ok((t, ch)) => println!("[{}{}] {t}\n", dir(&s), if ch { "，Hans-Hant 有改動" } else { "" }),
                        Err(e) => println!("[{}] ERR {e:?}\n", dir(&s)),
                    }
                }
            }
        }
        // 驗證 translate_blocking_timeout 的逾時路徑：故意給 1ms 上限，應回 Timeout 且不卡住；
        // 之後等 3 秒，確認晚到的回呼不會讓行程崩潰。
        Some("timeout-check") => {
            let r = apple::translate_blocking_timeout("en", "zh-Hant", "timeout check", std::time::Duration::from_millis(1));
            println!("1ms limit -> {:?}", r.as_ref().map(|_| "ok"));
            std::thread::sleep(std::time::Duration::from_secs(3));
            println!("late callback survived");
        }
        // 體感實驗路徑冒煙：走和 App 相同的 experiment_translate（配對 zh-TW ⇄ en）。
        Some("experiment") => {
            for s in load(&a[2]) {
                // 帶串流回呼，順便量「第一段譯文出現」與「完成」的時間。
                let t0 = std::time::Instant::now();
                let first = std::sync::Arc::new(std::sync::Mutex::new(None::<u128>));
                let (f2, n) = (first.clone(), std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));
                let n2 = n.clone();
                let cb: apple::PartialFn = Box::new(move |_p: &str| {
                    f2.lock().unwrap().get_or_insert(t0.elapsed().as_millis());
                    n2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                });
                // BENCH_NO_STREAM=1：走 App 現在的非串流路徑；BENCH_PREWARM=1：先預熱再翻（模擬第一次 ⌘C）。
                if std::env::var("BENCH_PREWARM").is_ok() {
                    apple::fm_prewarm_maybe();
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                let cb = if std::env::var("BENCH_NO_STREAM").is_ok() { None } else { Some(cb) };
                let r = apple::experiment_translate(&s.text, "zh-TW", "en", cb);
                eprintln!(
                    "  first_partial={:?}ms total={}ms partials={}",
                    first.lock().unwrap(), t0.elapsed().as_millis(), n.load(std::sync::atomic::Ordering::Relaxed)
                );
                match r {
                    Some((t, src, tgt)) => println!("[{src}->{tgt}] {t}"),
                    None => println!("None（會改走 MT）"),
                }
            }
        }
        // 根因探測（和 App 的 SUMI_SPIKE_APPLE_SELFTEST=fmrc 同一支函式），結果印在 stderr 的 log。
        Some("fmrc") => {
            let _ = env_logger::Builder::from_default_env().filter_level(log::LevelFilter::Info).try_init();
            let texts: Vec<String> = std::fs::read_to_string(&a[2]).unwrap()
                .split("\n---\n").map(|s| s.trim_end_matches('\n').to_string()).filter(|s| !s.trim().is_empty()).collect();
            let reps = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(6);
            apple::fm_rootcause(&texts, reps);
        }
        // 注入防線驗證：逐段走 experiment_translate（AI＋Apple 同時跑＋比對），log 在 stderr、譯文在 stdout。
        Some("guard") => {
            let _ = env_logger::Builder::from_default_env().filter_level(log::LevelFilter::Info).try_init();
            // 樣本以單獨一行 <<<SAMPLE>>> 分隔（樣本本身可能含 ---）。
            let raw = std::fs::read_to_string(&a[2]).unwrap();
            for (i, text) in raw.split("\n<<<SAMPLE>>>\n").map(str::trim).filter(|t| !t.is_empty()).enumerate() {
                eprintln!("#{i}");
                match apple::experiment_translate(text, "zh-TW", "en", None) {
                    Some((t, _, _)) => println!("#{i}\n{t}\n"),
                    None => println!("#{i}\nNone\n"),
                }
            }
        }
        Some("latency") => latency(&load(&a[2]), &a[3]),
        Some("blind") => blind(&load(&a[2]), &a[3]),
        Some("blind5") => blind5(&load(&a[2]), &a[3]),
        Some("long") => long(&load_long(&a[2]), &a[3]),
        _ => eprintln!("usage: status | show <samples> | latency <samples> <out> | blind <samples> <out> | blind5 <samples> <out> | long <long-samples> <out>"),
    }
}
