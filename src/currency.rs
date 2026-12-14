//! Currency questions: "100 usd to cny", "50 欧元换人民币", "10 euro naar yuan", "€1,50".
//!
//! Currencies go by their code, symbol or name in any of the three languages. Without a
//! target the amount goes to the **local currency** (GLOSSARY.md); the amount is read with
//! the **number format**. The rates themselves come from `online`.

use std::collections::HashMap;

use crate::catalog::Names;
use crate::i18n::{NumberFormat, t, tf};

pub struct Currency {
    pub code: &'static str,
    pub names: Names,
    /// Symbols and other words for it, lower case.
    pub aliases: &'static [&'static str],
}

const fn c(code: &'static str, zh: &'static str, en: &'static str, nl: &'static str, aliases: &'static [&'static str]) -> Currency {
    Currency { code, names: Names { zh, en, nl }, aliases }
}

/// The currencies kitje knows by name. `¥` is not listed: it depends on the local currency.
pub const CURRENCIES: &[Currency] = &[
    c("USD", "美元", "US dollar", "Amerikaanse dollar", &["$", "us$", "美金", "刀", "dollar", "dollars"]),
    c("EUR", "欧元", "euro", "euro", &["€", "euros"]),
    c("CNY", "人民币", "Chinese yuan", "Chinese yuan", &["￥", "rmb", "元", "块", "yuan", "renminbi"]),
    c("JPY", "日元", "Japanese yen", "Japanse yen", &["円", "yen"]),
    c("GBP", "英镑", "British pound", "Brits pond", &["£", "pound", "pounds", "sterling", "pound sterling", "pond"]),
    c("HKD", "港币", "Hong Kong dollar", "Hongkongse dollar", &["hk$", "港元"]),
    c("TWD", "新台币", "New Taiwan dollar", "Taiwanese dollar", &["nt$", "台币"]),
    c("KRW", "韩元", "South Korean won", "Zuid-Koreaanse won", &["₩", "won"]),
    c("AUD", "澳元", "Australian dollar", "Australische dollar", &["a$", "澳币"]),
    c("CAD", "加元", "Canadian dollar", "Canadese dollar", &["c$", "加币"]),
    c("SGD", "新加坡元", "Singapore dollar", "Singaporese dollar", &["s$", "新币"]),
    c("CHF", "瑞士法郎", "Swiss franc", "Zwitserse frank", &["瑞郎", "franc", "frank"]),
    c("RUB", "卢布", "Russian ruble", "Russische roebel", &["₽", "ruble", "rouble", "roebel"]),
    c("THB", "泰铢", "Thai baht", "Thaise baht", &["฿", "baht"]),
    c("INR", "印度卢比", "Indian rupee", "Indiase roepie", &["₹", "卢比", "rupee", "rupees", "roepie"]),
    c("MOP", "澳门元", "Macanese pataca", "Macause pataca", &["澳门币", "pataca"]),
    c("NZD", "新西兰元", "New Zealand dollar", "Nieuw-Zeelandse dollar", &["nz$", "纽元"]),
    c("MYR", "林吉特", "Malaysian ringgit", "Maleisische ringgit", &["马币", "ringgit"]),
    c("VND", "越南盾", "Vietnamese dong", "Vietnamese dong", &["₫", "dong"]),
    c("PHP", "菲律宾比索", "Philippine peso", "Filipijnse peso", &["₱", "比索"]),
    c("SEK", "瑞典克朗", "Swedish krona", "Zweedse kroon", &[]),
    c("NOK", "挪威克朗", "Norwegian krone", "Noorse kroon", &[]),
    c("DKK", "丹麦克朗", "Danish krone", "Deense kroon", &[]),
    c("PLN", "波兰兹罗提", "Polish zloty", "Poolse zloty", &["兹罗提", "zł", "zloty", "złoty"]),
    c("BRL", "巴西雷亚尔", "Brazilian real", "Braziliaanse real", &["r$", "雷亚尔", "real"]),
    c("MXN", "墨西哥比索", "Mexican peso", "Mexicaanse peso", &[]),
    c("TRY", "土耳其里拉", "Turkish lira", "Turkse lira", &["₺", "里拉", "lira"]),
    c("AED", "阿联酋迪拉姆", "UAE dirham", "VAE-dirham", &["迪拉姆", "dirham"]),
    c("SAR", "沙特里亚尔", "Saudi riyal", "Saoedische riyal", &["里亚尔", "riyal"]),
    c("ZAR", "南非兰特", "South African rand", "Zuid-Afrikaanse rand", &["兰特", "rand"]),
    c("IDR", "印尼盾", "Indonesian rupiah", "Indonesische roepia", &["rupiah"]),
];

fn find(code: &str) -> Option<&'static Currency> {
    CURRENCIES.iter().find(|c| c.code.eq_ignore_ascii_case(code))
}

/// The currency's name in the interface language, or its code.
pub fn name(code: &str) -> String {
    find(code).map(|c| c.names.title().to_string()).unwrap_or_else(|| code.to_string())
}

/// What the person's money is: the setting ("auto" or a code), else the currency of the
/// Windows regional format, else US dollars.
pub fn local_currency(setting: &str, system: &str) -> &'static str {
    let known = |code: &str| find(code.trim()).map(|c| c.code);
    match setting.trim() {
        "" | "auto" => known(system),
        code => known(code).or_else(|| known(system)),
    }
    .unwrap_or("USD")
}

/// What a currency question is read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context {
    pub local: &'static str,
    pub format: NumberFormat,
}

impl Context {
    pub fn current() -> Context {
        let cfg = crate::config::get();
        Context { local: local_currency(&cfg.local_currency, &system_currency()), format: NumberFormat::current() }
    }
}

/// The currency code of the Windows regional format, e.g. "EUR".
pub fn system_currency() -> String {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SINTLSYMBOL};
    let locale = crate::win::reg_string(windows::core::w!("Control Panel\\International"), windows::core::w!("LocaleName"));
    let locale: Option<Vec<u16>> = locale.map(|l| l.encode_utf16().chain(std::iter::once(0)).collect());
    let name = locale.as_ref().map(|l| windows::core::PCWSTR(l.as_ptr())).unwrap_or(windows::core::PCWSTR::null());
    let mut buf = [0u16; 16];
    let n = unsafe { GetLocaleInfoEx(name, LOCALE_SINTLSYMBOL, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1)])
}

/// A recognised currency question, whether or not rates are loaded yet.
#[derive(Debug, PartialEq)]
pub struct Query {
    pub amount: f64,
    pub from: &'static str,
    pub to: &'static str,
}

fn code_of(word: &str, ctx: Context) -> Option<&'static str> {
    let w = word.trim().to_lowercase();
    if w == "¥" {
        return Some(if ctx.local == "JPY" { "JPY" } else { "CNY" });
    }
    CURRENCIES
        .iter()
        .find(|c| {
            c.code.eq_ignore_ascii_case(&w) || c.aliases.contains(&w.as_str()) || c.names.all().iter().any(|n| n.to_lowercase() == w)
        })
        .map(|c| c.code)
}

/// Split "100usd", "$100", "100 美元" into amount and currency.
fn amount_and_currency(s: &str, ctx: Context) -> Option<(f64, &'static str)> {
    let s = s.trim();
    let is_num = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
    let num_start = s.find(|c: char| c.is_ascii_digit() || c == '.' || c == ',')?;
    let num_end = s[num_start..].find(|c: char| !is_num(c)).map(|i| num_start + i).unwrap_or(s.len());
    let text = &s[num_start..num_end];
    let amount: f64 = match ctx.format {
        NumberFormat::Dot => text.replace(',', "").parse().ok()?,
        NumberFormat::Comma => text.replace(',', ".").parse().ok()?,
    };
    let (before, after) = (s[..num_start].trim(), s[num_end..].trim());
    let code = match (before.is_empty(), after.is_empty()) {
        (true, false) => code_of(after, ctx)?,
        (false, true) => code_of(before, ctx)?,
        _ => return None,
    };
    Some((amount, code))
}

/// Where an amount goes when no target is written: the local currency, US dollars from the
/// local currency, euros from US dollars when those are local.
fn default_target(from: &'static str, local: &'static str) -> &'static str {
    match (from == local, local) {
        (false, _) => local,
        (true, "USD") => "EUR",
        (true, _) => "USD",
    }
}

pub fn parse(input: &str, ctx: Context) -> Option<Query> {
    let s = input.trim().trim_end_matches(['=', '?', '？']).trim();
    if s.is_empty() || s.len() > 48 || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let lower = s.to_lowercase();
    for sep in [" to ", " in ", " into ", " naar ", "=", "->", "→", "换成", "兑换", "换", "转", "兑", "等于多少", "是多少"] {
        if let Some((left, right)) = lower.split_once(sep) {
            let (amount, from) = amount_and_currency(left, ctx)?;
            let right = right.trim();
            let to = if right.is_empty() || right == "多少" {
                default_target(from, ctx.local)
            } else {
                code_of(right.trim_end_matches("多少").trim(), ctx)?
            };
            return Some(Query { amount, from, to });
        }
    }
    // "100 usd": needs an explicit currency word or symbol.
    let (amount, from) = amount_and_currency(&lower, ctx)?;
    Some(Query { amount, from, to: default_target(from, ctx.local) })
}

pub struct Answer {
    pub value: String,
    pub copy: String,
    pub detail: String,
}

/// The answer from rates in units per US dollar, `age_h` hours old. None if a code is
/// unknown to the rate source.
pub fn answer(q: &Query, per_usd: &HashMap<String, f64>, age_h: u64, format: NumberFormat) -> Option<Answer> {
    let v = q.amount / per_usd.get(q.from)? * per_usd.get(q.to)?;
    let rounded = trim(&if v.abs() >= 100.0 { format!("{v:.2}") } else { format!("{v:.4}") });
    let when = if age_h == 0 { t("currency.just_now") } else { tf("currency.hours_ago", &[("hours", &age_h.to_string())]) };
    Some(Answer {
        value: format!("{} {}", group(&rounded, format), q.to),
        copy: match format {
            NumberFormat::Dot => rounded,
            NumberFormat::Comma => rounded.replace('.', ","),
        },
        detail: tf(
            "currency.detail",
            &[
                ("amount", &group(&trim(&format!("{:.4}", q.amount)), format)),
                ("from", q.from),
                ("from_name", &name(q.from)),
                ("to_name", &name(q.to)),
                ("when", &when),
            ],
        ),
    })
}

fn trim(s: &str) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
}

/// "1234567.5" → "1,234,567.5", or "1.234.567,5" with a decimal comma.
fn group(s: &str, format: NumberFormat) -> String {
    let (thousands, decimal) = match format {
        NumberFormat::Dot => (',', '.'),
        NumberFormat::Comma => ('.', ','),
    };
    let (int, frac) = s.split_once('.').map(|(a, b)| (a, Some(b))).unwrap_or((s, None));
    let (sign, digits) = int.strip_prefix('-').map(|d| ("-", d)).unwrap_or(("", int));
    let mut out = String::from(sign);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(thousands);
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push(decimal);
        out.push_str(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    fn ctx(local: &'static str) -> Context {
        Context { local, format: NumberFormat::Dot }
    }

    fn q(s: &str, ctx: Context) -> Option<(f64, &'static str, &'static str)> {
        parse(s, ctx).map(|q| (q.amount, q.from, q.to))
    }

    #[test]
    fn a_written_target_always_wins() {
        for local in ["EUR", "USD", "CNY", "JPY"] {
            assert_eq!(q("10 euro to cny", ctx(local)), Some((10.0, "EUR", "CNY")));
            assert_eq!(q("10 欧元换人民币", ctx(local)), Some((10.0, "EUR", "CNY")));
            assert_eq!(q("10 euro naar yuan", ctx(local)), Some((10.0, "EUR", "CNY")));
            assert_eq!(q("10 eur in usd", ctx(local)), Some((10.0, "EUR", "USD")));
            assert_eq!(q("2000 日元 in usd", ctx(local)), Some((2000.0, "JPY", "USD")));
        }
    }

    #[test]
    fn without_a_target_it_goes_to_the_local_currency() {
        assert_eq!(q("10 usd", ctx("EUR")), Some((10.0, "USD", "EUR")));
        assert_eq!(q("10 eur", ctx("EUR")), Some((10.0, "EUR", "USD")));
        assert_eq!(q("10 usd", ctx("USD")), Some((10.0, "USD", "EUR")));
        assert_eq!(q("10 eur", ctx("USD")), Some((10.0, "EUR", "USD")));
        assert_eq!(q("100 人民币", ctx("CNY")), Some((100.0, "CNY", "USD")));
        assert_eq!(q("100usd", ctx("CNY")), Some((100.0, "USD", "CNY")));
        assert_eq!(q("100 usd =", ctx("CNY")), Some((100.0, "USD", "CNY")));
    }

    #[test]
    fn the_yen_sign_is_yuan_unless_the_local_currency_is_yen() {
        assert_eq!(q("¥100", ctx("JPY")), Some((100.0, "JPY", "USD")));
        assert_eq!(q("¥100", ctx("CNY")), Some((100.0, "CNY", "USD")));
        assert_eq!(q("¥100", ctx("EUR")), Some((100.0, "CNY", "EUR")));
    }

    #[test]
    fn amounts_follow_the_number_format() {
        let comma = Context { local: "USD", format: NumberFormat::Comma };
        assert_eq!(q("€1,50", comma), Some((1.5, "EUR", "USD")));
        assert_eq!(q("€1.50", comma), Some((1.5, "EUR", "USD")));
        assert_eq!(q("€1,50", ctx("USD")), Some((150.0, "EUR", "USD")));
        assert_eq!(q("$1,000", ctx("CNY")), Some((1000.0, "USD", "CNY")));
        assert_eq!(q("€1.50", ctx("USD")), Some((1.5, "EUR", "USD")));
    }

    #[test]
    fn currency_names_in_every_language() {
        assert_eq!(q("10 pond naar euro", ctx("EUR")), Some((10.0, "GBP", "EUR")));
        assert_eq!(q("10 renminbi to eur", ctx("EUR")), Some((10.0, "CNY", "EUR")));
        assert_eq!(q("10 swiss franc", ctx("EUR")), Some((10.0, "CHF", "EUR")));
        assert_eq!(q("10 Zwitserse frank", ctx("EUR")), Some((10.0, "CHF", "EUR")));
        assert_eq!(q("10 英镑", ctx("CNY")), Some((10.0, "GBP", "CNY")));
    }

    #[test]
    fn not_currency_questions() {
        assert_eq!(q("report 2023", ctx("EUR")), None);
        assert_eq!(q("100", ctx("EUR")), None);
        assert_eq!(q("10 km to mi", ctx("EUR")), None);
        assert_eq!(q("10 in", ctx("EUR")), None);
    }

    #[test]
    fn the_local_currency_follows_windows() {
        assert_eq!(local_currency("auto", "EUR"), "EUR");
        assert_eq!(local_currency("auto", "CNY"), "CNY");
        assert_eq!(local_currency("auto", "XYZ"), "USD");
        assert_eq!(local_currency("auto", ""), "USD");
        assert_eq!(local_currency("JPY", "EUR"), "JPY");
        assert_eq!(local_currency("nonsense", "EUR"), "EUR");
    }

    #[test]
    fn answers_name_currencies_in_the_interface_language() {
        let rates: HashMap<String, f64> = [("USD".to_string(), 1.0), ("EUR".to_string(), 0.5), ("CNY".to_string(), 7.0)].into();
        let query = Query { amount: 1234.5, from: "EUR", to: "CNY" };
        crate::i18n::set_test_language(Lang::Zh);
        let a = answer(&query, &rates, 0, NumberFormat::Dot).unwrap();
        assert_eq!(a.value, "17,283 CNY");
        assert_eq!(a.copy, "17283");
        assert!(a.detail.contains("1,234.5 EUR 欧元 → 人民币"), "{}", a.detail);
        crate::i18n::set_test_language(Lang::En);
        let a = answer(&Query { amount: 10.0, from: "USD", to: "EUR" }, &rates, 2, NumberFormat::Comma).unwrap();
        assert_eq!(a.value, "5 EUR");
        assert!(a.detail.contains("US dollar → euro"), "{}", a.detail);
        crate::i18n::set_test_language(Lang::Nl);
        let a = answer(&query, &rates, 0, NumberFormat::Comma).unwrap();
        assert_eq!(a.value, "17.283 CNY");
        assert!(a.detail.contains("1.234,5 EUR euro → Chinese yuan"), "{}", a.detail);
        let a = answer(&Query { amount: 1.0, from: "CNY", to: "EUR" }, &rates, 0, NumberFormat::Comma).unwrap();
        assert_eq!((a.value.as_str(), a.copy.as_str()), ("0,0714 EUR", "0,0714"));
    }

    #[test]
    #[ignore = "reads this machine's regional format"]
    fn reads_the_windows_currency() {
        let code = system_currency();
        println!("system currency: {code}, decimal: {:?}", crate::i18n::system_decimal());
        assert!(code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()), "{code:?}");
    }

    #[test]
    fn every_currency_has_three_names() {
        for c in CURRENCIES {
            assert!(!c.names.zh.is_empty() && !c.names.en.is_empty() && !c.names.nl.is_empty(), "{}", c.code);
            for a in c.aliases {
                assert_eq!(*a, a.to_lowercase(), "{}: aliases are lower case", c.code);
            }
        }
    }
}
