//! The few things that need the internet: dictionary look-ups (only text typed after the
//! dictionary prefix is sent) and exchange rates (one download, no search text sent).

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::currency;
use crate::i18n::NumberFormat;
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

/// None while rates are not loaded (or a code is unknown to the rate source).
pub fn convert(q: &currency::Query, format: NumberFormat) -> Option<currency::Answer> {
    let guard = RATES.read().unwrap();
    let rates = guard.as_ref()?;
    currency::answer(q, &rates.per_usd, now().saturating_sub(rates.fetched) / 3600, format)
}