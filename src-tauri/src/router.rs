//! 語言/路由層：依設定（固定目標 / 語言配對）解析目標語言並翻譯。
//! 配對用「方案 A」：先翻成「我的語言」，偵測到來源就是我的語言時才回頭翻成對照語言。
//! 紅線：不在此 log 內容。

use serde::{Deserialize, Serialize};

use crate::providers::{self, Provider, ProviderError};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LangMode {
    /// 永遠翻成固定的 `target_lang`（舊行為）。
    Fixed,
    /// 「我的語言 ⇄ 對照語言」雙向；其餘外語 fallback 到我的語言。
    Pairing,
}

impl Default for LangMode {
    fn default() -> Self {
        LangMode::Pairing
    }
}

/// 路由後的結果：含實際翻成的目標語言（給 UI 顯示用）。
#[derive(Clone)]
pub struct Routed {
    pub text: String,
    pub detected_source: Option<String>,
    pub target_lang: String,
}

/// 取語言碼的「基底語言」：去掉地區、轉小寫。`zh-TW`→`zh`、`EN-US`→`en`、`ZH`→`zh`。
fn base_lang(code: &str) -> String {
    code.split(['-', '_']).next().unwrap_or(code).to_lowercase()
}

/// 配對模式核心決策（純邏輯，可單測）：
/// 已先翻成「我的語言」並拿到偵測來源，是否該改翻成「對照語言」？
/// 規則：偵測到的來源 = 我的語言（基底相同）時 → true（要改翻對照語言）。
/// 其餘（對照語言 / 其他外語 / 偵測不到）→ false（維持我的語言，即 fallback）。
pub fn should_use_counterpart(
    detected: Option<&str>,
    my_lang: &str,
    counterpart: &str,
) -> bool {
    let my = base_lang(my_lang);
    let other = base_lang(counterpart);
    // 我的語言與對照語言基底相同（如 繁中⇄簡中）無法靠偵測分辨方向 → 不改翻，維持固定。
    if my == other {
        return false;
    }
    match detected {
        Some(code) => base_lang(code) == my,
        None => false, // 偵測不到 → fallback 到我的語言
    }
}

// ───────────── 本機判斷來源語言（決策 C，D14）─────────────
// Apple 引擎不會自動偵測來源，所以先在本機判斷、配對模式「先判斷、只翻一次」。
// 文字系統優先：假名→ja、韓文字母→ko、漢字→語法骨架規則（zh／en）；
// 拉丁字母 ≥15 個 → 系統 NaturalLanguage（信心 ≥0.8）；其餘 → en。

/// 語法骨架規則用的英文虛詞。
const EN_FUNCTION_WORDS: &[&str] = &[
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

fn is_kana(c: char) -> bool {
    ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{31f0}'..='\u{31ff}').contains(&c)
}

fn is_hangul(c: char) -> bool {
    ('\u{ac00}'..='\u{d7af}').contains(&c)
        || ('\u{1100}'..='\u{11ff}').contains(&c)
        || ('\u{3130}'..='\u{318f}').contains(&c)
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
        || (b.len() > 4
            && b.iter().any(|c| c.is_ascii_alphabetic())
            && !b.iter().any(|c| c.is_ascii_lowercase()))
}

/// 「語法骨架」規則：有漢字且沒有英文虛詞 → 中文；否則比較漢字數和英文詞數（不含識別字）。
pub fn detect_zh_or_en(s: &str) -> &'static str {
    let han = s.chars().filter(|c| is_han(*c)).count();
    if han == 0 {
        return "en";
    }
    let toks = latin_tokens(s);
    let has_function_word = toks.iter().any(|t| {
        let w = t.to_lowercase();
        let w = w.trim_matches(|c| ".,:'’".contains(c));
        EN_FUNCTION_WORDS.contains(&w)
    });
    if !has_function_word {
        return "zh";
    }
    let words = toks.iter().filter(|t| !is_identifier(t)).count();
    if han > words {
        "zh"
    } else {
        "en"
    }
}

/// 先看文字系統：有假名 → ja；有韓文字母 → ko；有漢字 → 語法骨架判 zh／en。
/// 都沒有（拉丁字母等）回 None，交給系統語言辨識。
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

/// 拉丁字母至少這麼多個才信系統辨識（短詞容易誤判）。
const MIN_LETTERS_FOR_SYSTEM: usize = 15;

/// 來源語言（基底碼，如 "zh"、"en"、"fr"）。純本機，不送任何外部服務。
pub fn detect_source(s: &str) -> String {
    detect_source_with(s, |t| providers::apple_ffi::detect_language(t))
}

/// 同上，系統辨識可注入（單元測試用）。
fn detect_source_with(s: &str, system: impl Fn(&str) -> Option<String>) -> String {
    if let Some(code) = detect_by_script(s) {
        return code.to_string();
    }
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= MIN_LETTERS_FOR_SYSTEM {
        if let Some(code) = system(s) {
            return base_lang(&code);
        }
    }
    "en".to_string()
}

/// 依設定解析目標並翻譯。Glance 與 Workbench 共用此入口。
pub async fn translate_routed(
    settings: &Settings,
    provider: Provider,
    api_key: &str,
    client: &reqwest::Client,
    text: &str,
) -> Result<Routed, ProviderError> {
    match settings.lang_mode {
        LangMode::Fixed => {
            let t =
                providers::translate(provider, client, api_key, text, &settings.target_lang).await?;
            Ok(Routed {
                text: t.text,
                detected_source: t.detected_source,
                target_lang: settings.target_lang.clone(),
            })
        }
        LangMode::Pairing => {
            let my = &settings.my_lang;
            let counterpart = &settings.counterpart_lang;
            // 先翻成「我的語言」。
            let first = providers::translate(provider, client, api_key, text, my).await?;
            if should_use_counterpart(first.detected_source.as_deref(), my, counterpart) {
                // 來源就是我的語言 → 改翻成對照語言。
                let second =
                    providers::translate(provider, client, api_key, text, counterpart).await?;
                Ok(Routed {
                    text: second.text,
                    detected_source: first.detected_source,
                    target_lang: counterpart.clone(),
                })
            } else {
                Ok(Routed {
                    text: first.text,
                    detected_source: first.detected_source,
                    target_lang: my.clone(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 以 我的語言=zh-TW、對照語言=en 為例（任務驗收的範例）。
    const MY: &str = "zh-TW";
    const CP: &str = "en";

    #[test]
    fn source_is_counterpart_keeps_my_lang() {
        // 英文來源（已翻成繁中）→ 不改翻，維持繁中。
        assert!(!should_use_counterpart(Some("en"), MY, CP));
    }

    #[test]
    fn source_is_my_lang_switches_to_counterpart() {
        // 中文來源 → 改翻成英文。偵測碼可能是 zh / zh-CN / zh-TW，基底皆 zh。
        assert!(should_use_counterpart(Some("zh"), MY, CP));
        assert!(should_use_counterpart(Some("zh-CN"), MY, CP));
        assert!(should_use_counterpart(Some("zh-TW"), MY, CP));
        assert!(should_use_counterpart(Some("ZH"), MY, CP)); // DeepL 大寫
    }

    #[test]
    fn other_language_falls_back_to_my_lang() {
        // 日文 / 西語等 → 維持繁中（fallback）。
        assert!(!should_use_counterpart(Some("ja"), MY, CP));
        assert!(!should_use_counterpart(Some("es"), MY, CP));
    }

    #[test]
    fn undetected_falls_back_to_my_lang() {
        assert!(!should_use_counterpart(None, MY, CP));
    }

    #[test]
    fn reversed_pairing_is_symmetric() {
        // 我的語言=en、對照語言=zh-TW（英語母語者）。
        assert!(should_use_counterpart(Some("en"), "en", "zh-TW")); // 英文來源→改翻中文
        assert!(!should_use_counterpart(Some("zh"), "en", "zh-TW")); // 中文來源→維持英文
    }

    #[test]
    fn same_base_pairing_never_switches() {
        // 繁中⇄簡中：基底都 zh，無法靠偵測分辨 → 不改翻。
        assert!(!should_use_counterpart(Some("zh"), "zh-TW", "zh-CN"));
    }

    // ---- 本機判斷來源語言（決策 C）----

    #[test]
    fn skeleton_rule_matches_prototype_edge_cases() {
        // spike dir_rules.py 的 20 個邊界測例（原型 0 錯）。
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
        // 日文含漢字也要判成日文（以前會被當中文、翻成英文）。
        assert_eq!(detect_by_script("今日は天気が良いので、公園を散歩しました。"), Some("ja"));
        assert_eq!(detect_by_script("カタカナだけ"), Some("ja"));
        assert_eq!(detect_by_script("오늘은 날씨가 좋네요."), Some("ko"));
        assert_eq!(detect_by_script("今天天氣很好。"), Some("zh"));
        assert_eq!(detect_by_script("Bonjour tout le monde"), None);
    }

    /// 自擬公開測例（不含私有樣本）。系統辨識以假函式代入，只測規則本身。
    #[test]
    fn detect_source_public_cases() {
        let no_system = |_: &str| None;
        let cases = [
            // 中文（含技術詞混寫）
            ("颱風預計明天清晨登陸。", "zh"),
            ("請在週五前把報告交給我。", "zh"),
            ("這個 bug 在 iOS 17 上才會出現", "zh"),
            ("部署失敗：找不到 config.yaml", "zh"),
            ("记得明天带伞", "zh"), // 簡體也是 zh
            ("已讀不回", "zh"),
            ("Docker image 太大了，要瘦身", "zh"),
            // 英文
            ("The build finished successfully in 42 seconds.", "en"),
            ("Please restart the server.", "en"),
            ("WARN [api-server] Connection pool exhausted (64/64)", "en"),
            ("Hello", "en"),
            ("npm ERR! code ERESOLVE", "en"),
            ("We should ship the 測試 build today", "en"),
            ("", "en"),
            ("12345", "en"),
            // 日文
            ("お疲れ様です。", "ja"),
            ("この関数は非推奨です", "ja"),
            ("ログインできません", "ja"),
            ("東京駅で待ち合わせしましょう。", "ja"),
            // 韓文
            ("감사합니다", "ko"),
            ("서버가 응답하지 않습니다.", "ko"),
            ("내일 회의는 취소되었습니다", "ko"),
            ("API 키가 잘못되었습니다", "ko"),
        ];
        for (s, want) in cases {
            assert_eq!(detect_source_with(s, no_system), want, "case: {s}");
        }
    }

    #[test]
    fn latin_text_uses_system_only_when_long_enough() {
        let fr = |_: &str| Some("fr".to_string());
        // ≥15 個字母 → 信系統辨識
        assert_eq!(detect_source_with("Bonjour tout le monde, ça va ?", fr), "fr");
        // 太短 → 當英文（短詞容易誤判）
        assert_eq!(detect_source_with("Merci", fr), "en");
        // 系統沒把握（None）→ 英文
        assert_eq!(detect_source_with("Lorem ipsum dolor sit amet consectetur", |_: &str| None), "en");
        // 系統回帶地區的碼 → 取基底
        assert_eq!(detect_source_with("Das ist ein ziemlich langer deutscher Satz.", |_: &str| Some("de-DE".into())), "de");
        // 有漢字／假名／韓文時不問系統
        assert_eq!(detect_source_with("今天天氣很好，我們去散步吧", |_: &str| Some("fr".into())), "zh");
    }

    /// 真的呼叫系統 NaturalLanguage（本機、不連網）。
    #[test]
    fn detect_source_with_system_recognizer() {
        assert_eq!(detect_source("Bonjour tout le monde, comment allez-vous aujourd'hui ?"), "fr");
        assert_eq!(detect_source("Guten Morgen, wie geht es Ihnen heute? Das Wetter ist schön."), "de");
        assert_eq!(detect_source("Buenos días, ¿cómo estás? Hoy hace muy buen tiempo."), "es");
        assert_eq!(detect_source("The quick brown fox jumps over the lazy dog."), "en");
        assert_eq!(detect_source("Ok"), "en");
    }
}
