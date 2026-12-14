//! Throwaway benchmark for research/pinyin.md (issue #5). Not part of kitje.
//!
//! Build one variant at a time:
//!   cargo build --release                         (baseline: plain substring match)
//!   cargo build --release --features use-pinyin   (pinyin crate + a small hand-written matcher)
//!   cargo build --release --features use-ib       (ib-matcher, pinyin feature only)
//!   cargo build --release --features use-lumen    (lumenkit-match = nucleo-matcher + pinyin)
//!   cargo build --release --features use-pinyinpro (pinyin_pro, no precompute)
//! Then run the exe: it prints which names each query finds and the time per keystroke
//! for ~1,000 names.

use std::hint::black_box;
use std::time::Instant;

/// Real-world app names (Chinese and English), then synthetic ones up to 1,000.
fn names() -> Vec<String> {
    let real = [
        "微信", "企业微信", "QQ", "QQ音乐", "腾讯会议", "钉钉", "飞书", "网易云音乐", "百度网盘",
        "阿里云盘", "搜狗输入法", "微软拼音", "记事本", "计算器", "画图", "截图工具", "设置",
        "文件资源管理器", "命令提示符", "控制面板", "任务管理器", "注册表编辑器", "重庆银行",
        "中国银行", "招商银行", "建设银行", "长江证券", "迅雷", "爱奇艺", "优酷", "哔哩哔哩",
        "WPS Office", "WPS文字", "WPS表格", "有道词典", "有道云笔记", "印象笔记", "剪映",
        "格式工厂", "360安全卫士", "火绒安全", "腾讯电脑管家", "Microsoft Edge", "Google Chrome",
        "Firefox", "Visual Studio Code", "Visual Studio 2022", "Windows PowerShell", "Terminal",
        "Notepad++", "7-Zip File Manager", "Everything", "PowerToys", "Steam", "Spotify",
        "Microsoft Teams", "Outlook", "Word", "Excel", "PowerPoint", "OneNote", "Paint",
        "Snipping Tool", "Calculator", "Settings", "Task Manager", "Registry Editor",
        "Control Panel", "Command Prompt", "Git Bash", "Docker Desktop", "Postman", "Figma",
        "Obsidian", "Zotero", "VLC media player", "OBS Studio", "Discord", "Slack", "Zoom",
        "Telegram", "WhatsApp", "Blender", "GIMP", "Inkscape", "Audacity", "KeePassXC",
    ];
    let zh_a = [
        "系统", "网络", "音乐", "视频", "图片", "文档", "数据", "安全", "云", "游戏", "办公",
        "开发", "设计", "翻译", "地图", "银行", "长城", "重量", "行情", "音乐会",
    ];
    let zh_b = ["助手", "管理器", "中心", "工具", "播放器", "浏览器", "编辑器", "大师", "精灵", "专业版"];
    let en_a = [
        "Adobe", "Autodesk", "Intel", "NVIDIA", "Realtek", "Dell", "Lenovo", "HP", "Logitech",
        "Razer", "JetBrains", "Oracle", "VMware", "Python", "Node.js",
    ];
    let en_b = [
        "Updater", "Control Center", "Settings", "Uninstall", "Help", "Monitor", "Studio", "Tools",
        "Driver", "Assistant",
    ];
    let mut out: Vec<String> = real.iter().map(|s| s.to_string()).collect();
    'outer: for i in 0.. {
        for (a, b) in [
            (zh_a[i % zh_a.len()], zh_b[(i / zh_a.len()) % zh_b.len()]),
        ] {
            out.push(format!("{a}{b} {}", i / (zh_a.len() * zh_b.len()) + 1));
        }
        out.push(format!(
            "{} {} {}",
            en_a[i % en_a.len()],
            en_b[(i / en_a.len()) % en_b.len()],
            i / (en_a.len() * en_b.len()) + 1
        ));
        if out.len() >= 1000 {
            break 'outer;
        }
    }
    out.truncate(1000);
    out
}

/// Each query is typed one character at a time; every prefix is one keystroke.
const QUERIES: &[&str] = &[
    "wx", "weixi", "weixin", "wei xin", "微x", "qqyy", "cq", "zq", "chongqing", "zhongqingyinhang",
    "yh", "yinxing", "zgyh", "jsb", "notepad", "vsc", "wps", "cmd", "pinyi",
];

fn main() {
    let names = names();
    let n_zh = names.iter().filter(|s| !s.is_ascii()).count();
    println!("variant: {}", VARIANT);
    println!("names: {} ({} with non-ASCII)", names.len(), n_zh);

    let t = Instant::now();
    let mut m = Matcher::new(&names);
    println!("index build: {:?}", t.elapsed());

    // Correctness: what the full queries find (first 6 hits).
    for q in QUERIES {
        let hits = m.search(q);
        let shown: Vec<&str> = hits.iter().take(6).map(|&i| names[i].as_str()).collect();
        println!("{q:>18} -> {:>4} hits {:?}", hits.len(), shown);
    }

    // Speed: every prefix of every query, repeated.
    let keystrokes: Vec<String> = QUERIES
        .iter()
        .flat_map(|q| {
            let cs: Vec<char> = q.chars().collect();
            (1..=cs.len()).map(move |k| cs[..k].iter().collect::<String>())
        })
        .collect();
    let rounds = 200;
    let t = Instant::now();
    let mut total = 0usize;
    for _ in 0..rounds {
        for k in &keystrokes {
            total += black_box(m.search(black_box(k))).len();
        }
    }
    let el = t.elapsed();
    let per = el / (rounds * keystrokes.len()) as u32;
    println!(
        "keystrokes: {} x {} rounds, total hits {}, per keystroke (1,000 names): {:?}",
        keystrokes.len(),
        rounds,
        total,
        per
    );
}

// ---------------------------------------------------------------- baseline
#[cfg(not(any(feature = "use-pinyin", feature = "use-ib", feature = "use-lumen", feature = "use-pinyinpro")))]
const VARIANT: &str = "baseline (lowercase substring only)";
#[cfg(not(any(feature = "use-pinyin", feature = "use-ib", feature = "use-lumen", feature = "use-pinyinpro")))]
struct Matcher(Vec<String>);
#[cfg(not(any(feature = "use-pinyin", feature = "use-ib", feature = "use-lumen", feature = "use-pinyinpro")))]
impl Matcher {
    fn new(names: &[String]) -> Self {
        Self(names.iter().map(|s| s.to_lowercase()).collect())
    }
    fn search(&mut self, q: &str) -> Vec<usize> {
        let q = q.to_lowercase();
        (0..self.0.len()).filter(|&i| self.0[i].contains(&q)).collect()
    }
}

// ---------------------------------------------------------------- pinyin crate
#[cfg(feature = "use-pinyin")]
const VARIANT: &str = "pinyin 0.11 (heteronym, plain) + hand-written matcher";
#[cfg(feature = "use-pinyin")]
struct Matcher(Vec<Vec<(char, Vec<&'static str>)>>);
#[cfg(feature = "use-pinyin")]
impl Matcher {
    fn new(names: &[String]) -> Self {
        use pinyin::ToPinyinMulti;
        Self(
            names
                .iter()
                .map(|s| {
                    s.chars()
                        .map(|c| {
                            let lc = c.to_lowercase().next().unwrap_or(c);
                            let mut buf = [0u8; 4];
                            let one: &str = c.encode_utf8(&mut buf);
                            let readings = one
                                .to_pinyin_multi()
                                .next()
                                .flatten()
                                .map(|m| m.into_iter().map(|p| p.plain()).collect())
                                .unwrap_or_default();
                            (lc, readings)
                        })
                        .collect()
                })
                .collect(),
        )
    }
    fn search(&mut self, q: &str) -> Vec<usize> {
        let q: Vec<char> = q.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
        (0..self.0.len())
            .filter(|&i| {
                let name = &self.0[i];
                (0..name.len()).any(|s| at(name, s, &q))
            })
            .collect()
    }
}
/// Does `q` match `name` starting at char `i`? Each char matches as itself, as a full
/// pinyin reading, as the reading's first letter, or (last one only) a reading prefix.
#[cfg(feature = "use-pinyin")]
fn at(name: &[(char, Vec<&'static str>)], i: usize, q: &[char]) -> bool {
    if q.is_empty() {
        return true;
    }
    if i >= name.len() {
        return false;
    }
    let (c, readings) = &name[i];
    if *c == q[0] && at(name, i + 1, &q[1..]) {
        return true;
    }
    for r in readings {
        let rb = r.as_bytes();
        if rb[0] as char == q[0] && at(name, i + 1, &q[1..]) {
            return true;
        }
        let k = rb.len().min(q.len());
        if rb[..k].iter().zip(&q[..k]).all(|(a, b)| *a as char == *b) {
            if k == q.len() {
                return true; // query ends inside this reading
            }
            if at(name, i + 1, &q[rb.len()..]) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------- ib-matcher
#[cfg(feature = "use-ib")]
const VARIANT: &str = "ib-matcher 0.4.5 (features std, pinyin, perf)";
#[cfg(feature = "use-ib")]
struct Matcher {
    names: Vec<String>,
    data: &'static ib_matcher::pinyin::PinyinData,
}
#[cfg(feature = "use-ib")]
impl Matcher {
    fn new(names: &[String]) -> Self {
        use ib_matcher::pinyin::{PinyinData, PinyinNotation};
        let data = Box::leak(Box::new(PinyinData::new(
            PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter,
        )));
        Self { names: names.to_vec(), data }
    }
    fn search(&mut self, q: &str) -> Vec<usize> {
        use ib_matcher::matcher::{IbMatcher, PinyinMatchConfig};
        use ib_matcher::pinyin::PinyinNotation;
        let q: String = q.chars().filter(|c| !c.is_whitespace()).collect();
        // One matcher per keystroke, sharing the pinyin data.
        let m = IbMatcher::builder(q.as_str())
            .case_insensitive(true)
            .is_pattern_partial(true)
            .pinyin(
                PinyinMatchConfig::builder(PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter)
                    .data(self.data)
                    .case_insensitive(true)
                    .build(),
            )
            .build();
        (0..self.names.len())
            .filter(|&i| m.is_match(self.names[i].as_str()))
            .collect()
    }
}

// ---------------------------------------------------------------- lumenkit-match
#[cfg(feature = "use-lumen")]
const VARIANT: &str = "lumenkit-match 0.1 (nucleo-matcher + pinyin)";
#[cfg(feature = "use-lumen")]
struct Matcher(lumenkit_match::TextMatch);
#[cfg(feature = "use-lumen")]
impl Matcher {
    fn new(names: &[String]) -> Self {
        let none: &[String] = &[];
        Self(lumenkit_match::TextMatch::new(names.iter().map(|s| (s.as_str(), none))))
    }
    fn search(&mut self, q: &str) -> Vec<usize> {
        self.0.search(q)
    }
}

// ---------------------------------------------------------------- pinyin_pro
#[cfg(feature = "use-pinyinpro")]
const VARIANT: &str = "pinyin_pro 3.29.4 (match_pinyin, continuous)";
#[cfg(feature = "use-pinyinpro")]
struct Matcher(Vec<String>);
#[cfg(feature = "use-pinyinpro")]
impl Matcher {
    fn new(names: &[String]) -> Self {
        Self(names.to_vec())
    }
    fn search(&mut self, q: &str) -> Vec<usize> {
        use pinyin_pro::options::MatchOptions;
        let opts = MatchOptions { continuous: true, ..Default::default() };
        (0..self.0.len())
            .filter(|&i| pinyin_pro::match_pinyin(&self.0[i], q, opts.clone()).is_some())
            .collect()
    }
}