//! Spike bench（spike/apple-translation）：Apple Translation 延遲量測 + 三欄盲評表。
//!
//! 用法（在 src-tauri/ 下）：
//!   cargo run --release --example apple_translate_bench -- status
//!   cargo run --release --example apple_translate_bench -- show    <samples.txt>
//!   cargo run --release --example apple_translate_bench -- latency <samples.txt> <out_dir>
//!   cargo run --release --example apple_translate_bench -- blind   <samples.txt> <out_dir>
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
    let raw = apple::translate_blocking(s.src, s.tgt, &s.text)?;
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
    let x = (i as u64 + 1).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    P[((x >> 33) % 6) as usize]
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
            for (s, t) in [("en", "zh-Hant"), ("zh-Hant", "en"), ("en", "xx")] {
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
        Some("latency") => latency(&load(&a[2]), &a[3]),
        Some("blind") => blind(&load(&a[2]), &a[3]),
        _ => eprintln!("usage: status | show <samples> | latency <samples> <out> | blind <samples> <out>"),
    }
}
