//! The few things that need the internet: dictionary look-ups (only text typed after the
//! dictionary prefix is sent) and exchange rates (one download, no search text sent).

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::i18n::{t, tf};
use crate::net;

pub enum Request {
    Dict { id: u64, word: String },
    Rates,
}

pub enum Response {
    Dict { id: u64, entries: Result<Vec<DictEntry>, String> },
    RatesReady,
}

#[derive(Clone, Debug)]
pub struct DictEntry {
    pub word: String,
    pub meaning: String,
}

pub fn spawn(on_result: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Response>) {
    let (tx, rx) = channel::<Request>();
    let (resp_tx, resp_rx) = channel();
    std::thread::Builder::new()
        .name("online".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                let (mut dict, mut rates) = (None, false);
                let mut take = |r: Request| match r {
                    Request::Dict { id, word } => dict = Some((id, word)),
                    Request::Rates => rates = true,
                };
                take(first);
                // Typing: wait a moment, then look up only the newest word.
                std::thread::sleep(Duration::from_millis(160));
                while let Ok(r) = rx.try_recv() {
                    take(r);
                }
                if rates {
                    ensure_rates();
                    if resp_tx.send(Response::RatesReady).is_err() {
                        break;
                    }
                    on_result();
                }
                if let Some((id, word)) = dict {
                    if resp_tx.send(Response::Dict { id, entries: lookup(&word) }).is_err() {
                        break;
                    }
                    on_result();
                }
            }
        })
        .expect("spawn online thread");
    (tx, resp_rx)
}

// ---------------------------------------------------------------------------------------------
// Dictionary

fn lookup(word: &str) -> Result<Vec<DictEntry>, String> {
    let url = format!(
        "https://dict.youdao.com/suggest?num=6&ver=3.0&doctype=json&cache=false&le=en&q={}",
        crate::config::url_encode(word)
    );
    let body = net::get(&url, 3000)?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| crate::i18n::t("dictionary.bad_data"))?;
    let entries = v["data"]["entries"].as_array().cloned().unwrap_or_default();
    Ok(entries
        .iter()
        .filter_map(|e| {
            Some(DictEntry {
                word: e["entry"].as_str()?.to_string(),
                meaning: e["explain"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect())
}

pub fn dict_web_url(word: &str) -> String {
    format!("https://www.youdao.com/result?word={}&lang=en", crate::config::url_encode(word))
}

// ---------------------------------------------------------------------------------------------
// Currency

struct Rates {
    /// Units per 1 USD.
    per_usd: HashMap<String, f64>,
    fetched: u64,
}

static RATES: LazyLock<RwLock<Option<Rates>>> = LazyLock::new(|| RwLock::new(load_cached()));

const MAX_AGE_SECS: u64 = 12 * 3600;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn cache_file() -> std::path::PathBuf {
    crate::config::dir().join("rates.json")
}

fn parse_rates(body: &str) -> Option<HashMap<String, f64>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let map = v["rates"].as_object()?;
    let rates: HashMap<String, f64> =
        map.iter().filter_map(|(k, v)| Some((k.to_ascii_uppercase(), v.as_f64()?))).collect();
    (!rates.is_empty()).then_some(rates)
}

fn load_cached() -> Option<Rates> {
    let text = std::fs::read_to_string(cache_file()).ok()?;
    let (stamp, body) = text.split_once('\n')?;
    Some(Rates { per_usd: parse_rates(body)?, fetched: stamp.trim().parse().ok()? })
}

/// Download rates unless the cached ones are fresh. Runs on the online thread.
fn ensure_rates() {
    let fresh = RATES.read().unwrap().as_ref().is_some_and(|r| now().saturating_sub(r.fetched) < MAX_AGE_SECS);
    if fresh {
        return;
    }
    let Ok(body) = net::get("https://open.er-api.com/v6/latest/USD", 4000) else { return };
    let Some(per_usd) = parse_rates(&body) else { return };
    let fetched = now();
    let _ = std::fs::create_dir_all(crate::config::dir());
    let _ = std::fs::write(cache_file(), format!("{fetched}\n{body}"));
    *RATES.write().unwrap() = Some(Rates { per_usd, fetched });
}

pub fn rates_need_refresh() -> bool {
    RATES.read().unwrap().as_ref().is_none_or(|r| now().saturating_sub(r.fetched) >= MAX_AGE_SECS)
}

/// A recognised "100 usd to cny" style question, whether or not rates are loaded yet.
#[derive(Debug, PartialEq)]
pub struct CurrencyQuery {
    pub amount: f64,
    pub from: String,
    pub to: String,
}

pub struct CurrencyAnswer {
    pub value: String,
    pub copy: String,
    pub detail: String,
}

fn currency_code(word: &str) -> Option<&'static str> {
    let w = word.trim().to_lowercase();
    let code = match w.as_str() {
        "$" | "usd" | "美元" | "美金" | "刀" | "dollar" | "dollars" | "us$" => "USD",
        "¥" | "￥" | "cny" | "rmb" | "人民币" | "元" | "块" | "yuan" => "CNY",
        "€" | "eur" | "欧元" | "euro" | "euros" => "EUR",
        "jpy" | "日元" | "円" | "yen" => "JPY",
        "£" | "gbp" | "英镑" | "pound sterling" => "GBP",
        "hkd" | "港币" | "港元" | "hk$" => "HKD",
        "twd" | "新台币" | "台币" | "nt$" => "TWD",
        "krw" | "韩元" | "₩" | "won" => "KRW",
        "aud" | "澳元" | "澳币" => "AUD",
        "cad" | "加元" | "加币" => "CAD",
        "sgd" | "新加坡元" | "新币" => "SGD",
        "chf" | "瑞郎" | "瑞士法郎" => "CHF",
        "rub" | "卢布" | "₽" => "RUB",
        "thb" | "泰铢" | "฿" => "THB",
        "inr" | "卢比" | "₹" => "INR",
        "mop" | "澳门元" | "澳门币" => "MOP",
        "nzd" | "纽元" | "新西兰元" => "NZD",
        "myr" | "马币" | "林吉特" => "MYR",
        "vnd" | "越南盾" => "VND",
        "php" | "比索" => "PHP",
        "sek" | "瑞典克朗" => "SEK",
        "nok" | "挪威克朗" => "NOK",
        "dkk" | "丹麦克朗" => "DKK",
        "brl" | "雷亚尔" => "BRL",
        "mxn" | "墨西哥比索" => "MXN",
        "try" | "里拉" => "TRY",
        "aed" | "迪拉姆" => "AED",
        "sar" | "里亚尔" => "SAR",
        "zar" | "兰特" => "ZAR",
        "pln" | "兹罗提" => "PLN",
        "idr" | "印尼盾" => "IDR",
        _ => return None,
    };
    Some(code)
}

fn currency_name(code: &str) -> &str {
    match code {
        "USD" => "美元",
        "CNY" => "人民币",
        "EUR" => "欧元",
        "JPY" => "日元",
        "GBP" => "英镑",
        "HKD" => "港币",
        "TWD" => "新台币",
        "KRW" => "韩元",
        "AUD" => "澳元",
        "CAD" => "加元",
        "SGD" => "新加坡元",
        "CHF" => "瑞士法郎",
        "RUB" => "卢布",
        "THB" => "泰铢",
        "INR" => "印度卢比",
        _ => code,
    }
}

/// Split "100usd", "$100", "100 美元" into amount and currency word.
fn amount_and_currency(s: &str) -> Option<(f64, &'static str)> {
    let s = s.trim();
    let is_num = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
    let num_start = s.find(|c: char| c.is_ascii_digit())?;
    let num_end = s[num_start..].find(|c: char| !is_num(c)).map(|i| num_start + i).unwrap_or(s.len());
    let amount: f64 = s[num_start..num_end].replace(',', "").parse().ok()?;
    let (before, after) = (s[..num_start].trim(), s[num_end..].trim());
    let code = match (before.is_empty(), after.is_empty()) {
        (true, false) => currency_code(after)?,
        (false, true) => currency_code(before)?,
        _ => return None,
    };
    Some((amount, code))
}

pub fn parse_currency(input: &str) -> Option<CurrencyQuery> {
    let s = input.trim().trim_end_matches(['=', '?', '？']).trim();
    if s.is_empty() || s.len() > 40 || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let lower = s.to_lowercase();
    for sep in [" to ", " in ", " into ", "=", "->", "→", "换成", "兑换", "换", "转", "兑", "等于多少", "是多少"] {
        if let Some((left, right)) = lower.split_once(sep) {
            let (amount, from) = amount_and_currency(left)?;
            let right = right.trim();
            let to = if right.is_empty() || right == "多少" {
                if from == "CNY" { "USD" } else { "CNY" }
            } else {
                currency_code(right.trim_end_matches("多少").trim())?
            };
            return Some(CurrencyQuery { amount, from: from.into(), to: to.into() });
        }
    }
    // "100 usd": to CNY (or to USD from CNY). Needs an explicit currency word or symbol.
    let (amount, from) = amount_and_currency(&lower)?;
    let to = if from == "CNY" { "USD" } else { "CNY" };
    Some(CurrencyQuery { amount, from: from.into(), to: to.into() })
}

/// None while rates are not loaded (or a code is unknown to the rate source).
pub fn convert(q: &CurrencyQuery) -> Option<CurrencyAnswer> {
    let guard = RATES.read().unwrap();
    let rates = guard.as_ref()?;
    let from = rates.per_usd.get(&q.from)?;
    let to = rates.per_usd.get(&q.to)?;
    let v = q.amount / from * to;
    let rounded = if v.abs() >= 100.0 { format!("{v:.2}") } else { format!("{v:.4}") };
    let rounded = if rounded.contains('.') {
        rounded.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        rounded
    };
    let age_h = now().saturating_sub(rates.fetched) / 3600;
    let when = if age_h == 0 { t("currency.just_now") } else { tf("currency.hours_ago", &[("hours", &age_h.to_string())]) };
    Some(CurrencyAnswer {
        value: format!("{} {}", group(&rounded), q.to),
        copy: rounded,
        detail: tf(
            "currency.detail",
            &[
                ("amount", &group(&trim_amount(q.amount))),
                ("from", &q.from),
                ("from_name", currency_name(&q.from)),
                ("to_name", currency_name(&q.to)),
                ("when", &when),
            ],
        ),
    })
}

fn trim_amount(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// "1234567.5" -> "1,234,567.5"
fn group(s: &str) -> String {
    let (int, frac) = s.split_once('.').map(|(a, b)| (a, Some(b))).unwrap_or((s, None));
    let (sign, digits) = int.strip_prefix('-').map(|d| ("-", d)).unwrap_or(("", int));
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn currency_parsing() {
        let q = |s| parse_currency(s).map(|q| (q.amount, q.from, q.to));
        assert_eq!(q("100 usd to cny"), Some((100.0, "USD".into(), "CNY".into())));
        assert_eq!(q("100usd"), Some((100.0, "USD".into(), "CNY".into())));
        assert_eq!(q("$1,000"), Some((1000.0, "USD".into(), "CNY".into())));
        assert_eq!(q("50 欧元换人民币"), Some((50.0, "EUR".into(), "CNY".into())));
        assert_eq!(q("100 人民币"), Some((100.0, "CNY".into(), "USD".into())));
        assert_eq!(q("2000 日元 in usd"), Some((2000.0, "JPY".into(), "USD".into())));
        assert_eq!(q("report 2023"), None);
        assert_eq!(q("100"), None);
        assert_eq!(q("10 km to mi"), None);
        assert_eq!(group("1234567.5"), "1,234,567.5");
        assert_eq!(group("-1234"), "-1,234");
    }
}
