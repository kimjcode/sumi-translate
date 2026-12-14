//! 繁中後處理（決策 F，計畫 1.9）：Apple 引擎翻成繁中後，
//! ① 只把 Big5 常用字以外的字轉成繁體（全量 Hans→Hant 會把 沉→沈、采→採 等 44 字改錯）；
//! ② 套 OpenCC 台灣詞彙表（TWPhrases，Apache-2.0，見 resources/OPENCC-LICENSE.txt），軟件→軟體 等。
//! 純本機、不 log 內容。

use std::collections::HashMap;
use std::sync::OnceLock;

use super::apple_ffi;

const TW_PHRASES: &str = include_str!("../../resources/opencc-TWPhrases.txt");

struct Phrases {
    map: HashMap<String, String>,
    /// 最長詞條的字數（最長匹配用）。
    max_len: usize,
}

fn phrases() -> &'static Phrases {
    static P: OnceLock<Phrases> = OnceLock::new();
    P.get_or_init(|| parse(TW_PHRASES))
}

fn parse(data: &str) -> Phrases {
    let mut map = HashMap::new();
    let mut max_len = 0;
    for line in data.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let Some((from, to)) = line.split_once('\t') else { continue };
        // 多個候選以空白分隔時取第一個（與 OpenCC 相同）。
        let Some(first) = to.split_whitespace().next() else { continue };
        max_len = max_len.max(from.chars().count());
        map.insert(from.to_string(), first.to_string());
    }
    Phrases { map, max_len }
}

/// 套詞彙表：由左到右、每個位置取最長的詞條（正向最長匹配）。
fn apply_phrases(text: &str, p: &Phrases) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        let longest = p.max_len.min(chars.len() - i);
        for len in (1..=longest).rev() {
            let word: String = chars[i..i + len].iter().collect();
            if let Some(to) = p.map.get(&word) {
                out.push_str(to);
                i += len;
                continue 'outer;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 繁中後處理：Big5 閘門 → 台灣詞彙表 → 刪全形標點後的半形空白。
pub fn to_taiwan(text: &str) -> String {
    trim_space_after_fullwidth_punct(&apply_phrases(&apple_ffi::hans_to_hant_gated(text), phrases()))
}

/// 中文全形標點後面不該有半形空白（Kim 2026-12-14：Apple Translation 快速模式常輸出「捕魚。 每天早上」）。
const FULLWIDTH_PUNCT: &[char] = &['。', '，', '、', '；', '：', '！', '？', '」', '』', '）', '】', '》', '〉', '…'];

/// 刪掉全形標點後面緊接的半形空白／tab（連續幾個都刪）；換行保留。
fn trim_space_after_fullwidth_punct(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_punct = false;
    for c in text.chars() {
        if after_punct && (c == ' ' || c == '\t') {
            continue;
        }
        after_punct = FULLWIDTH_PUNCT.contains(&c);
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// spike 實測：全量 Hans→Hant 會改錯的 Big5 常用字，閘門必須一個都不動。
    #[test]
    fn big5_common_ambiguous_chars_are_untouched() {
        let chars = "丑丰么于云仆佣儿几占后听喂坏夸尸帘干并彷征愿扑挂挽斗晒朴杆杠杰沉泄涌漓筑腌舍苧范荐虫虱采";
        assert_eq!(chars.chars().count(), 44);
        assert_eq!(apple_ffi::hans_to_hant_gated(chars), chars);
        // 句子裡也一樣
        assert_eq!(to_taiwan("他的心情很沉重，採用新方案"), "他的心情很沉重，採用新方案");
    }

    #[test]
    fn simplified_leftovers_are_fixed() {
        assert_eq!(to_taiwan("連線超时"), "連線超時");
        assert_eq!(to_taiwan("请确认"), "請確認");
        assert_eq!(to_taiwan("使用者体验"), "使用者體驗");
    }

    #[test]
    fn taiwan_wording_is_applied() {
        assert_eq!(to_taiwan("請更新軟件"), "請更新軟體");
        assert_eq!(to_taiwan("網絡連線失敗"), "網路連線失敗");
        assert_eq!(to_taiwan("打開設置頁面"), "打開設定頁面");
    }

    #[test]
    fn general_words_removed_from_table_stay() {
        // 決策 0.3：「打開」「消息」是一般詞，不換（spike 換錯清單）。
        assert_eq!(to_taiwan("打開盒子"), "打開盒子");
        assert_eq!(to_taiwan("好消息"), "好消息");
        let p = phrases();
        assert!(!p.map.contains_key("打開") && !p.map.contains_key("消息"));
        assert!(p.map.len() > 500, "table loaded: {}", p.map.len());
    }

    #[test]
    fn longest_match_wins_and_non_chinese_passes_through() {
        let p = parse("# c\nab\tX\nabc\tY Z\n");
        assert_eq!(apply_phrases("abcab-", &p), "YX-");
        assert_eq!(to_taiwan("Build v2.3.1 OK"), "Build v2.3.1 OK");
    }

    #[test]
    fn half_width_space_after_fullwidth_punct_is_removed() {
        let f = trim_space_after_fullwidth_punct;
        assert_eq!(f("他每天出海捕魚。 每天早上都很早起。"), "他每天出海捕魚。每天早上都很早起。");
        assert_eq!(f("。 ABC"), "。ABC");
        assert_eq!(f("好，  然後\t、\t下一步"), "好，然後\t、下一步", "只刪標點後面的");
        assert_eq!(f("「完成」 了！ 真的？ 對；  是： 嗎… 」 （註） 結束"), "「完成」了！真的？對；是：嗎…」（註）結束");
        // 換行保留（空白在換行前也刪）
        assert_eq!(f("第一段。\n下一段"), "第一段。\n下一段");
        assert_eq!(f("第一段。 \n下一段"), "第一段。\n下一段");
        // 非全形標點後的空白不動
        assert_eq!(f("Sumi 1.0 版. Hello world, 你好 世界"), "Sumi 1.0 版. Hello world, 你好 世界");
        assert_eq!(f(""), "");
    }

    #[test]
    fn to_taiwan_also_trims_space_after_punct() {
        assert_eq!(to_taiwan("確認。 然后继续"), to_taiwan("確認。然后继续"));
        assert!(!to_taiwan("確認。 然後").contains(' '));
    }
}
