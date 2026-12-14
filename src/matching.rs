//! How well a name matches what was typed: **direct matching** on the name's own text, and
//! **pinyin matching** for names with Chinese characters (see GLOSSARY.md).
//!
//! Both use the same tiers: the whole name, the start of the name, a word in it, its
//! initials, somewhere inside it. Within a tier a pinyin match ranks a little below a direct
//! one. Everything's file results only use direct matching (issue #6).

use std::sync::LazyLock;

use ib_matcher::matcher::{IbMatcher, PinyinMatchConfig};
use ib_matcher::pinyin::{PinyinData, PinyinNotation};

/// How much lower a pinyin match ranks than a direct match of the same tier.
const PINYIN_PENALTY: i64 = 50;

static PINYIN: LazyLock<PinyinData> =
    LazyLock::new(|| PinyinData::new(PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter));

/// What was typed, prepared once and matched against many names.
pub struct Needle {
    /// Lowercase.
    text: String,
    pinyin: Option<IbMatcher<'static>>,
}

impl Needle {
    /// `text` is what was typed; `pinyin` turns pinyin matching on.
    pub fn new(text: &str, pinyin: bool) -> Self {
        let text = text.trim().to_lowercase();
        // Pinyin ignores the spaces and apostrophes people put between syllables.
        let squeezed: String = text.chars().filter(|c| !c.is_whitespace() && *c != '\'').collect();
        let pinyin = (pinyin && !squeezed.is_empty()).then(|| {
            IbMatcher::builder(squeezed.as_str())
                .case_insensitive(true)
                .is_pattern_partial(true)
                .pinyin(
                    PinyinMatchConfig::builder(PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter)
                        .data(&PINYIN)
                        .case_insensitive(true)
                        .build(),
                )
                .build()
        });
        Self { text, pinyin }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Score of a lowercase name: 0 for no match, higher is better.
    pub fn score(&self, name: &str) -> i64 {
        let direct = direct_score(name, &self.text);
        match &self.pinyin {
            Some(m) if has_han(name) => direct.max(pinyin_score(m, name)),
            _ => direct,
        }
    }
}

fn has_han(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F))
}

/// The direct-match tiers, measured in characters of the name.
fn pinyin_score(m: &IbMatcher<'static>, name: &str) -> i64 {
    let chars = |s: &str| s.chars().count() as i64;
    let len = chars(name);
    let tier = if let Some(hit) = m.test(name) {
        let rest = chars(&name[hit.end()..]);
        // A syllable not typed to the end counts the same: results don't jump while typing.
        if rest == 0 { 1000 } else { 800 - rest.min(100) }
    } else if m.is_match(name) {
        400 - len.min(100)
    } else {
        return 0;
    };
    tier - PINYIN_PENALTY
}

/// Direct matching. Both are lowercase.
pub fn direct_score(name: &str, needle: &str) -> i64 {
    let terms: Vec<&str> = needle.split_whitespace().collect();
    if terms.is_empty() {
        return 0;
    }
    if name == needle {
        return 1000;
    }
    if name.starts_with(needle) {
        return 800 - (name.chars().count() as i64 - needle.chars().count() as i64).min(100);
    }
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || "-_.()[]".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| w.starts_with(needle)) {
        return 600 - (name.chars().count() as i64).min(100);
    }
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if terms.len() == 1 && needle.chars().count() >= 2 && initials.starts_with(needle) {
        return 550;
    }
    if name.contains(needle) {
        return 400 - (name.chars().count() as i64).min(100);
    }
    if terms.iter().all(|t| name.contains(t)) {
        return 250;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(name: &str, typed: &str) -> i64 {
        Needle::new(typed, true).score(&name.to_lowercase())
    }

    #[test]
    fn every_way_of_typing_finds_weixin() {
        for typed in ["weixin", "wx", "weix", "wxin", "微x", "weixi", "wei xin", "wei'xin", "WeiXin"] {
            assert!(score("微信", typed) > 0, "{typed}");
        }
        assert_eq!(score("微信", "abc"), 0);
    }

    #[test]
    fn an_unfinished_syllable_stays_in_its_tier() {
        assert_eq!(score("微信", "weixi"), score("微信", "weixin"));
        assert_eq!(score("微信", "wx"), score("微信", "weixin"));
    }

    #[test]
    fn pinyin_uses_the_direct_tiers() {
        let whole = score("微信", "wx");
        let start = score("微信读书", "wx");
        let middle = score("企业微信", "wx");
        assert!(whole > start && start > middle && middle > 0, "{whole} {start} {middle}");
        // Same tiers as direct matching of a Latin name.
        assert!(whole > direct_score("wxwork", "wx"));
        assert!(middle < direct_score("ab wx", "wx"));
    }

    #[test]
    fn direct_ranks_first_within_a_tier() {
        // Both match from the start of a four-character name.
        assert!(score("wx工具", "wx") > score("微信工具", "wx"));
        assert!(score("微信", "微信") > score("微信", "weixin"));
    }

    #[test]
    fn switched_off_leaves_direct_matching_only() {
        let n = Needle::new("weixin", false);
        assert_eq!(n.score("微信"), 0);
        assert!(Needle::new("微", false).score("微信") > 0);
    }

    #[test]
    fn names_without_han_rank_as_before() {
        for (name, typed) in [("chrome", "chr"), ("google chrome", "chrome"), ("visual studio code", "vsc"), ("notepad", "pad"), ("x", "abc")] {
            assert_eq!(Needle::new(typed, true).score(name), direct_score(name, typed), "{name} / {typed}");
        }
    }

    /// Timing per keystroke over the real app list, and traditional names. Run by hand:
    /// `cargo test --release matching -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn keystroke_cost_and_traditional_names() {
        crate::apps::load_now();
        let apps = crate::apps::snapshot();
        for typed in ["w", "we", "wei", "weix", "weixi", "weixin", "wx", "chrome"] {
            let t = std::time::Instant::now();
            let n = Needle::new(typed, true);
            let hits = apps.iter().filter(|a| n.score(&a.lower) > 0).count();
            let with = t.elapsed();
            let t = std::time::Instant::now();
            let n = Needle::new(typed, false);
            let _ = apps.iter().filter(|a| n.score(&a.lower) > 0).count();
            println!("{typed:>7}: {hits:>3} hits, {:>6} µs with pinyin, {:>6} µs without ({} apps)", with.as_micros(), t.elapsed().as_micros(), apps.len());
        }
        for (name, typed) in [("網易雲音樂", "wyyyy"), ("網易雲音樂", "wangyiyun"), ("騰訊會議", "txhy"), ("微軟", "weiruan"), ("記事本", "jsb"), ("繁體中文", "fantizhongwen")] {
            println!("{name} / {typed}: {}", score(name, typed));
        }
    }

    #[test]
    fn heteronyms_use_every_reading() {
        assert!(score("重庆", "cq") > 0);
        assert!(score("重庆", "zq") > 0);
    }
}
