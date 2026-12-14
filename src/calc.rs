//! Spotlight-style calculator for the search box.
//!
//! [`evaluate`] runs on every keystroke with the raw query. It understands arithmetic and
//! functions (`3 sqrt(4) + 2^10`), base conversion (`255 to hex`) and unit conversion
//! (`10 km to mi`, `100 f to c`, `1 亩 to m2`). Anything that does not clearly look like a
//! calculation returns `None`, so ordinary searches such as `report 2023`, `v2`, `42` or
//! `2023-01-05` never produce a calculator hit.

use std::f64::consts::{E, GOLDEN_RATIO, PI, TAU};

use crate::i18n::{t, tf};
pub use crate::i18n::NumberFormat;

/// A calculator hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// Shown big as the result title, e.g. "84", "6.2137 mi", "0xFF", "21.1 °C".
    pub value: String,
    /// What Enter copies: the bare number/text without unit, e.g. "6.2137", "0xFF".
    pub copy: String,
    /// Short Chinese subtitle, e.g. "计算器", "单位换算 · 公里 → 英里", "进制转换 · 十六进制".
    pub detail: String,
}

/// Evaluates a search query as a calculation, or returns `None` if it is not one. `format`
/// says which decimal separator the input and the answer use.
pub fn evaluate(input: &str, format: NumberFormat) -> Option<Answer> {
    let mut a = evaluate_in(input, format)?;
    if format == NumberFormat::Comma {
        // The number always comes first in the value: "2.5", "6.21 mi".
        let copy = a.copy.replace('.', ",");
        a.value = a.value.replacen(&a.copy, &copy, 1);
        a.copy = copy;
    }
    Some(a)
}

fn evaluate_in(input: &str, format: NumberFormat) -> Option<Answer> {
    if input.len() > 256 {
        return None;
    }
    let norm = normalize(input);
    let s = norm.trim().trim_end_matches('=').trim_end();
    if s.is_empty()
        || looks_like_date(s)
        || !s.chars().any(|c| c.is_ascii_digit() || "+-*/^%!&|<>()°×÷".contains(c))
    {
        return None;
    }
    let toks = lex(s, format)?;
    if let Some(answer) = convert(&toks) {
        return Some(answer);
    }
    let mut p = Parser { toks: &toks, pos: 0, math: false };
    let v = p.expr()?;
    if p.pos != toks.len() || !p.math || !v.is_finite() {
        return None; // a bare number/constant is a search, not a calculation
    }
    let text = fmt_num(v, 12);
    Some(Answer { value: text.clone(), copy: text, detail: t("calc.calculator") })
}

// ---------------------------------------------------------------------------------------------
// Input clean-up

/// Folds full-width forms (`１２＋３`, `（`), `℃`/`℉` and Unicode minus into plain ASCII.
fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for c in input.chars() {
        match c {
            '\u{FF01}'..='\u{FF5E}' => out.push(char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)),
            '\u{3000}' => out.push(' '),
            '℃' => out.push_str("°C"),
            '℉' => out.push_str("°F"),
            'º' => out.push('°'),
            '−' => out.push('-'),
            '⋅' => out.push('*'),
            _ => out.push(c),
        }
    }
    out
}

/// `2023-01-05`, `2023-01`, `2023/1/5`, `5/1/2023`: dates, not subtractions.
fn looks_like_date(s: &str) -> bool {
    let sep = match s.chars().find(|c| !c.is_ascii_digit()) {
        Some(c @ ('-' | '/')) => c,
        _ => return false,
    };
    let mut lens = [0usize; 3];
    let mut n = 0;
    for part in s.split(sep) {
        if n == 3 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        lens[n] = part.len();
        n += 1;
    }
    let short = |r: std::ops::Range<usize>| lens[r].iter().all(|l| (1..=2).contains(l));
    n >= 2 && ((lens[0] == 4 && short(1..n)) || (n == 3 && lens[2] == 4 && short(0..2)))
}

// ---------------------------------------------------------------------------------------------
// Lexer

const MAX_TOKENS: usize = 128;
const MAX_DEPTH: usize = 32;

/// Chinese conversion keywords, longest first ("转" alone last).
const ZH_CONV: &[&str] = &["转换成", "转换为", "转化为", "换算成", "转成", "转为", "换成", "转"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok<'a> {
    Num(f64),
    /// A word: function, constant, unit, keyword (`to`, `of`, `mod`, `xor`) or Chinese run.
    Ident(&'a str),
    /// Single-char operator; `**` becomes `^`, `<<`/`>>` become `<`/`>`, `×÷` become `*/`.
    Op(char),
    /// A Chinese conversion keyword such as `转` or `换成`.
    Conv,
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

/// Splits normalized input into tokens; fails on any character a calculation cannot contain.
/// With a decimal comma, `;` separates function arguments and a lone `,` is not allowed.
fn lex(s: &str, format: NumberFormat) -> Option<Vec<Tok<'_>>> {
    let comma = format == NumberFormat::Comma;
    let mut toks = Vec::with_capacity(16);
    let mut parens: Vec<bool> = Vec::new(); // true = function-argument list
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        let rest = &s[i..];
        let len = if c.is_whitespace() {
            c.len_utf8()
        } else if c.is_ascii_digit()
            || ((c == '.' || (comma && c == ',')) && rest[1..].starts_with(|d: char| d.is_ascii_digit()))
        {
            let (v, len) = lex_number(rest, parens.last() == Some(&true), format)?;
            toks.push(Tok::Num(v));
            len
        } else if c.is_ascii_alphabetic() {
            let len = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '²' || ch == '³'))
                .unwrap_or(rest.len());
            toks.push(Tok::Ident(&rest[..len]));
            len
        } else if matches!(c, 'π' | 'τ' | 'φ') {
            toks.push(Tok::Ident(&rest[..c.len_utf8()]));
            c.len_utf8()
        } else if is_cjk(c) {
            if let Some(k) = ZH_CONV.iter().find(|k| rest.starts_with(*k)) {
                toks.push(Tok::Conv);
                k.len()
            } else {
                let mut len = 0;
                for ch in rest.chars() {
                    if !is_cjk(ch) || (len > 0 && ZH_CONV.iter().any(|k| rest[len..].starts_with(*k))) {
                        break;
                    }
                    len += ch.len_utf8();
                }
                toks.push(Tok::Ident(&rest[..len]));
                len
            }
        } else {
            let (op, len) = if rest.starts_with("**") {
                ('^', 2)
            } else if rest.starts_with("<<") {
                ('<', 2)
            } else if rest.starts_with(">>") {
                ('>', 2)
            } else {
                let op = match c {
                    ';' if comma => ',',
                    ',' if comma => return None,
                    '×' => '*',
                    '÷' => '/',
                    '+' | '-' | '*' | '/' | '^' | '%' | '!' | '&' | '|' | '(' | ')' | ',' | '°' | '=' => c,
                    _ => return None,
                };
                (op, c.len_utf8())
            };
            if op == '(' {
                parens.push(matches!(toks.last(), Some(Tok::Ident(w)) if func_name(w).is_some()));
                if parens.len() > MAX_DEPTH {
                    return None;
                }
            } else if op == ')' {
                parens.pop();
            }
            toks.push(Tok::Op(op));
            len
        };
        i += len;
        if toks.len() > MAX_TOKENS {
            return None;
        }
    }
    Some(toks)
}

/// Lexes a number: decimal (`.5`, `1e3`, `1,000,000`), `0x`, `0b` or `0o`. With a decimal
/// point, a comma only groups thousands outside function arguments and when followed by
/// exactly 3 digits. With a decimal comma, `,` and `.` both mark the decimals and nothing
/// groups thousands.
fn lex_number(s: &str, in_args: bool, format: NumberFormat) -> Option<(f64, usize)> {
    let comma = format == NumberFormat::Comma;
    let b = s.as_bytes();
    let digit = |k: usize| b.get(k).is_some_and(u8::is_ascii_digit);
    if b[0] == b'0' && b.len() > 2 {
        let radix = match b[1] {
            b'x' | b'X' => 16,
            b'b' | b'B' => 2,
            b'o' | b'O' => 8,
            _ => 0,
        };
        let n = if radix == 0 { 0 } else { b[2..].iter().take_while(|c| (**c as char).is_digit(radix)).count() };
        if n > 0 {
            return Some((u64::from_str_radix(&s[2..2 + n], radix).ok()? as f64, 2 + n));
        }
    }
    let mut j = 0;
    while digit(j) {
        j += 1;
    }
    let mut grouped = false;
    if !comma && !in_args && (1..=3).contains(&j) {
        while b.get(j) == Some(&b',') && digit(j + 1) && digit(j + 2) && digit(j + 3) && !digit(j + 4) {
            j += 4;
            grouped = true;
        }
    }
    if (b.get(j) == Some(&b'.') || (comma && b.get(j) == Some(&b','))) && digit(j + 1) {
        j += 1;
        while digit(j) {
            j += 1;
        }
    }
    if matches!(b.get(j), Some(b'e' | b'E')) {
        let mut k = j + 1;
        if matches!(b.get(k), Some(b'+' | b'-')) {
            k += 1;
        }
        if digit(k) {
            while digit(k) {
                k += 1;
            }
            j = k;
        }
    }
    let text = &s[..j];
    let v = if grouped {
        text.replace(',', "").parse().ok()?
    } else if comma {
        text.replace(',', ".").parse().ok()?
    } else {
        text.parse().ok()?
    };
    Some((v, j))
}

// ---------------------------------------------------------------------------------------------
// Expression parser (evaluates while parsing)

const FUNCS: &[&str] = &[
    "sqrt", "cbrt", "abs", "ln", "log", "log2", "log10", "exp", "sin", "cos", "tan", "asin", "acos",
    "atan", "atan2", "sinh", "cosh", "tanh", "floor", "ceil", "round", "min", "max", "pow", "gcd",
    "lcm", "hypot", "deg", "rad",
];

fn func_name(w: &str) -> Option<&'static str> {
    FUNCS.iter().copied().find(|f| f.eq_ignore_ascii_case(w))
}

/// Named constants; `e` is lowercase-only so `E-1` stays a search.
fn constant(w: &str) -> Option<f64> {
    if w == "e" {
        return Some(E);
    }
    let lower = |name: &str| w.eq_ignore_ascii_case(name);
    if lower("pi") || w == "π" {
        Some(PI)
    } else if lower("tau") || w == "τ" {
        Some(TAU)
    } else if lower("phi") || w == "φ" {
        Some(GOLDEN_RATIO)
    } else {
        None
    }
}

/// Recursive-descent parser. Precedence, low to high: `|`, `xor`, `&`, shifts, `+ -`,
/// `* / % mod` and implicit multiplication, unary sign, `^` (right-assoc), postfix `! % °`.
struct Parser<'t, 'a> {
    toks: &'t [Tok<'a>],
    pos: usize,
    /// Set once a real operation happens, so a bare `42` or `pi` is not a calculator hit.
    math: bool,
}

impl<'a> Parser<'_, 'a> {
    fn peek(&self) -> Option<Tok<'a>> {
        self.toks.get(self.pos).copied()
    }

    fn peek2(&self) -> Option<Tok<'a>> {
        self.toks.get(self.pos + 1).copied()
    }

    fn eat(&mut self, op: char) -> bool {
        let hit = self.peek() == Some(Tok::Op(op));
        self.pos += hit as usize;
        hit
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let hit = matches!(self.peek(), Some(Tok::Ident(w)) if w.eq_ignore_ascii_case(word));
        self.pos += hit as usize;
        hit
    }

    /// Accepts `)` or end of input, so half-typed `sqrt(16` already shows 4.
    fn close(&mut self) -> Option<()> {
        (self.eat(')') || self.pos == self.toks.len()).then_some(())
    }

    fn int_op(&mut self, a: f64, b: f64, f: fn(i64, i64) -> Option<i64>) -> Option<f64> {
        self.math = true;
        Some(f(to_int(a)?, to_int(b)?)? as f64)
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.bit_xor()?;
        while self.eat('|') {
            let r = self.bit_xor()?;
            v = self.int_op(v, r, |a, b| Some(a | b))?;
        }
        Some(v)
    }

    fn bit_xor(&mut self) -> Option<f64> {
        let mut v = self.bit_and()?;
        while self.eat_word("xor") {
            let r = self.bit_and()?;
            v = self.int_op(v, r, |a, b| Some(a ^ b))?;
        }
        Some(v)
    }

    fn bit_and(&mut self) -> Option<f64> {
        let mut v = self.shift()?;
        while self.eat('&') {
            let r = self.shift()?;
            v = self.int_op(v, r, |a, b| Some(a & b))?;
        }
        Some(v)
    }

    fn shift(&mut self) -> Option<f64> {
        let mut v = self.sum()?;
        loop {
            let f: fn(i64, i64) -> Option<i64> = if self.eat('<') {
                |a, b| a.checked_shl(u32::try_from(b).ok()?)
            } else if self.eat('>') {
                |a, b| a.checked_shr(u32::try_from(b).ok()?)
            } else {
                break;
            };
            let r = self.sum()?;
            v = self.int_op(v, r, f)?;
        }
        Some(v)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            let sign = if self.eat('+') {
                1.0
            } else if self.eat('-') {
                -1.0
            } else {
                break;
            };
            let r = self.product()?;
            let out = v + sign * r;
            // Cancel float noise: 0.1 + 0.2 - 0.3 is 0, not 5.55e-17.
            v = if out.abs() < 1e-12 * v.abs().max(r.abs()) { 0.0 } else { out };
            self.math = true;
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            match self.peek() {
                Some(Tok::Op('*')) => {
                    self.pos += 1;
                    v *= self.unary()?;
                }
                Some(Tok::Op('/')) => {
                    self.pos += 1;
                    v /= self.unary()?;
                }
                Some(Tok::Op('%')) => {
                    self.pos += 1; // postfix percent was handled already, so this is modulo
                    v %= self.unary()?;
                }
                Some(Tok::Ident(w)) if w.eq_ignore_ascii_case("mod") => {
                    self.pos += 1;
                    v %= self.unary()?;
                }
                // Implicit multiplication: 2pi, 2(3+4), 3 sqrt(4).
                Some(Tok::Op('(')) => v *= self.power()?,
                Some(Tok::Ident(w)) if func_name(w).is_some() || constant(w).is_some() => v *= self.power()?,
                _ => break,
            }
            self.math = true;
        }
        Some(v)
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return self.unary().map(|v| -v);
        }
        if self.eat('+') {
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.postfix()?;
        if self.eat('^') {
            self.math = true;
            let exp = self.unary()?; // recursion makes it right-associative
            return Some(base.powf(exp));
        }
        Some(base)
    }

    /// `%` is a percent sign when nothing operand-like follows it, otherwise modulo.
    fn percent_here(&self) -> bool {
        match self.peek2() {
            None | Some(Tok::Conv) => true,
            Some(Tok::Op(c)) => c != '(',
            Some(Tok::Ident(w)) => ["of", "mod", "xor", "to", "in"].iter().any(|k| w.eq_ignore_ascii_case(k)),
            Some(Tok::Num(_)) => false,
        }
    }

    fn postfix(&mut self) -> Option<f64> {
        let mut v = self.primary()?;
        loop {
            match self.peek() {
                Some(Tok::Op('!')) => {
                    self.pos += 1;
                    v = factorial(v)?;
                    self.math = true;
                }
                Some(Tok::Op('%')) if self.percent_here() => {
                    self.pos += 1;
                    v /= 100.0;
                    self.math = true;
                    if self.eat_word("of") {
                        v *= self.unary()?; // 20% of 150
                    }
                }
                Some(Tok::Op('°')) => {
                    self.pos += 1;
                    v = v.to_radians();
                }
                Some(Tok::Ident(w)) if w.eq_ignore_ascii_case("deg") && self.peek2() != Some(Tok::Op('(')) => {
                    self.pos += 1;
                    v = v.to_radians();
                }
                _ => break,
            }
        }
        Some(v)
    }

    fn primary(&mut self) -> Option<f64> {
        let tok = self.peek()?;
        self.pos += 1;
        match tok {
            Tok::Num(v) => Some(v),
            Tok::Op('(') => {
                let v = self.expr()?;
                self.close()?;
                Some(v)
            }
            Tok::Ident(w) => {
                if let Some(c) = constant(w) {
                    return Some(c);
                }
                let name = func_name(w)?;
                self.math = true;
                let mut args = Vec::new();
                if self.eat('(') {
                    if !self.eat(')') {
                        loop {
                            args.push(self.expr()?);
                            if !self.eat(',') {
                                break;
                            }
                        }
                        self.close()?;
                    }
                } else if matches!(self.peek(), Some(Tok::Num(_))) {
                    args.push(self.power()?); // sqrt 16, sin 30°
                } else {
                    return None;
                }
                call(name, &args)
            }
            _ => None,
        }
    }
}

/// Exact integer view of a float, for bitwise ops, factorial, gcd and base conversion.
fn to_int(v: f64) -> Option<i64> {
    (v.is_finite() && v.fract() == 0.0 && v.abs() < 9.2e18).then_some(v as i64)
}

fn factorial(v: f64) -> Option<f64> {
    let n = to_int(v).filter(|n| (0..=170).contains(n))?;
    Some((2..=n).fold(1.0, |acc, k| acc * k as f64))
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Snaps trig noise such as sin(pi) = 1.2e-16 to 0.
fn snap(x: f64) -> f64 {
    if x.abs() < 1e-14 { 0.0 } else { x }
}

fn call(name: &str, a: &[f64]) -> Option<f64> {
    let r = match (name, a) {
        ("sqrt", [x]) => x.sqrt(),
        ("cbrt", [x]) => x.cbrt(),
        ("abs", [x]) => x.abs(),
        ("ln", [x]) => x.ln(),
        ("log" | "log10", [x]) => x.log10(),
        ("log", [x, base]) => x.ln() / base.ln(),
        ("log2", [x]) => x.log2(),
        ("exp", [x]) => x.exp(),
        ("sin", [x]) => snap(x.sin()),
        ("cos", [x]) => snap(x.cos()),
        ("tan", [x]) => match snap(x.tan()) {
            t if t.abs() > 1e15 => return None, // tan(90°)
            t => t,
        },
        ("asin", [x]) => x.asin(),
        ("acos", [x]) => x.acos(),
        ("atan", [x]) => x.atan(),
        ("atan2", [y, x]) => y.atan2(*x),
        ("sinh", [x]) => x.sinh(),
        ("cosh", [x]) => x.cosh(),
        ("tanh", [x]) => x.tanh(),
        ("floor", [x]) => x.floor(),
        ("ceil", [x]) => x.ceil(),
        ("round", [x]) => x.round(),
        ("round", [x, digits]) => {
            let d = to_int(*digits).filter(|d| (-15..=15).contains(d))?;
            let p = 10f64.powi(d as i32);
            (x * p).round() / p
        }
        ("min", [_, ..]) => a.iter().copied().fold(f64::INFINITY, f64::min),
        ("max", [_, ..]) => a.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        ("pow", [x, y]) => x.powf(*y),
        ("gcd", [_, ..]) => {
            let mut g = 0;
            for &x in a {
                g = gcd(g, to_int(x)?.unsigned_abs());
            }
            g as f64
        }
        ("lcm", [_, ..]) => {
            let mut l: u64 = 1;
            for &x in a {
                let n = to_int(x)?.unsigned_abs();
                if n == 0 {
                    return Some(0.0);
                }
                l = (l / gcd(l, n)).checked_mul(n)?;
            }
            l as f64
        }
        ("hypot", [_, _, ..]) => a.iter().map(|x| x * x).sum::<f64>().sqrt(),
        ("deg", [x]) => x.to_degrees(),
        ("rad", [x]) => x.to_radians(),
        _ => return None,
    };
    Some(r)
}

/// Evaluates a whole token slice (the source side of a conversion).
fn eval_all(toks: &[Tok]) -> Option<f64> {
    let mut p = Parser { toks, pos: 0, math: false };
    let v = p.expr()?;
    (p.pos == toks.len() && v.is_finite()).then_some(v)
}

// ---------------------------------------------------------------------------------------------
// Conversions: `<expr> [unit] (to|in|=|转|换成) <unit|base>`

/// Tries every conversion keyword from the right, so `5 in in cm` and `10 cm to in` work.
fn convert(toks: &[Tok]) -> Option<Answer> {
    for i in (1..toks.len().saturating_sub(1)).rev() {
        let keyword = match toks[i] {
            Tok::Conv | Tok::Op('=') => true,
            Tok::Ident(w) => w.eq_ignore_ascii_case("to") || w.eq_ignore_ascii_case("in"),
            _ => false,
        };
        if !keyword {
            continue;
        }
        let (left, right) = (&toks[..i], &toks[i + 1..]);
        let hit = if let Some(radix) = base_target(right) {
            base_answer(left, radix)
        } else if let Some(to) = unit_of(right) {
            unit_answer(left, to)
        } else {
            None
        };
        if hit.is_some() {
            return hit;
        }
    }
    None
}

/// `hex`, `binary`, `十六进制`, `16进制` ... → radix.
fn base_target(t: &[Tok]) -> Option<u32> {
    match t {
        [Tok::Ident(w)] => {
            let is = |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(w));
            if is(&["hex", "hexadecimal", "十六进制"]) {
                Some(16)
            } else if is(&["dec", "decimal", "十进制"]) {
                Some(10)
            } else if is(&["bin", "binary", "二进制"]) {
                Some(2)
            } else if is(&["oct", "octal", "八进制"]) {
                Some(8)
            } else {
                None
            }
        }
        [Tok::Num(n), Tok::Ident("进制")] => [2u32, 8, 10, 16].into_iter().find(|r| *r as f64 == *n),
        _ => None,
    }
}

fn base_answer(left: &[Tok], radix: u32) -> Option<Answer> {
    let n = to_int(eval_all(left)?)?;
    let (sign, m) = (if n < 0 { "-" } else { "" }, n.unsigned_abs());
    let (text, name) = match radix {
        16 => (format!("{sign}0x{m:X}"), "calc.hex"),
        2 => (format!("{sign}0b{m:b}"), "calc.bin"),
        8 => (format!("{sign}0o{m:o}"), "calc.oct"),
        _ => (n.to_string(), "calc.dec"),
    };
    Some(Answer { value: text.clone(), copy: text, detail: tf("calc.base", &[("base", &t(name))]) })
}

/// Converts `left` (an expression followed by a unit) into `to`.
fn unit_answer(left: &[Tok], to: &'static Unit) -> Option<Answer> {
    for n in [3, 2, 1] {
        if left.len() <= n {
            continue;
        }
        let (expr, unit) = left.split_at(left.len() - n);
        let Some(from) = unit_of(unit) else { continue };
        if from.cat != to.cat {
            return None;
        }
        let Some(v) = eval_all(expr) else { continue };
        let base = v * from.factor + from.offset;
        let mut r = (base - to.offset) / to.factor;
        // 32 °F → °C should be 0, not 5.7e-14 left over from the offsets.
        if r.abs() < 1e-12 * (base.abs() + to.offset.abs()) / to.factor {
            r = 0.0;
        }
        if !r.is_finite() {
            return None;
        }
        let num = fmt_num(r, 10);
        return Some(Answer {
            value: format!("{num} {}", to.sym),
            copy: num,
            detail: tf("calc.units", &[("from", from.display_name()), ("to", to.display_name())]),
        });
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Units

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cat {
    Length,
    Mass,
    Temp,
    Data,
    Time,
    Area,
    Volume,
    Speed,
    Angle,
    Energy,
    Pressure,
}
use Cat::*;

/// A unit: `value * factor + offset` gives the category's base unit (m, kg, K, bit, s, m²,
/// m³, m/s, rad, J, Pa).
struct Unit {
    cat: Cat,
    /// Canonical short symbol shown after the number.
    sym: &'static str,
    /// Chinese display name for the subtitle (falls back to the symbol); also accepted as input.
    zh: &'static str,
    factor: f64,
    offset: f64,
    /// Extra accepted spellings, matched case-insensitively.
    names: &'static [&'static str],
}

impl Unit {
    /// The unit's name in the subtitle: the Chinese name in Chinese, the symbol otherwise.
    fn display_name(&self) -> &'static str {
        if crate::i18n::current() == crate::i18n::Lang::Zh { self.zh } else { self.sym }
    }
}

const fn u(cat: Cat, sym: &'static str, zh: &'static str, factor: f64, names: &'static [&'static str]) -> Unit {
    Unit { cat, sym, zh, factor, offset: 0.0, names }
}

static UNITS: &[Unit] = &[
    u(Length, "mm", "毫米", 1e-3, &["millimeter", "millimeters", "millimetre", "millimetres"]),
    u(Length, "cm", "厘米", 1e-2, &["centimeter", "centimeters", "centimetre", "centimetres"]),
    u(Length, "dm", "分米", 0.1, &["decimeter", "decimeters", "decimetre", "decimetres"]),
    u(Length, "m", "米", 1.0, &["meter", "meters", "metre", "metres"]),
    u(Length, "km", "公里", 1e3, &["kilometer", "kilometers", "kilometre", "kilometres", "千米"]),
    u(Length, "in", "英寸", 0.0254, &["inch", "inches"]),
    u(Length, "ft", "英尺", 0.3048, &["foot", "feet"]),
    u(Length, "yd", "码", 0.9144, &["yard", "yards"]),
    u(Length, "mi", "英里", 1609.344, &["mile", "miles"]),
    u(Length, "nmi", "海里", 1852.0, &["nauticalmile", "nauticalmiles"]),
    u(Length, "里", "里", 500.0, &["华里"]),
    u(Length, "尺", "尺", 1.0 / 3.0, &["市尺"]),
    u(Length, "寸", "寸", 1.0 / 30.0, &["市寸"]),
    u(Mass, "mg", "毫克", 1e-6, &["milligram", "milligrams"]),
    u(Mass, "g", "克", 1e-3, &["gram", "grams", "gramme", "grammes"]),
    u(Mass, "kg", "千克", 1.0, &["kilogram", "kilograms", "kilo", "kilos", "公斤"]),
    u(Mass, "t", "吨", 1e3, &["tonne", "tonnes", "ton", "tons"]),
    u(Mass, "oz", "盎司", 0.028_349_523_125, &["ounce", "ounces"]),
    u(Mass, "lb", "磅", 0.453_592_37, &["lbs", "pound", "pounds"]),
    u(Mass, "st", "英石", 6.350_293_18, &["stone", "stones"]),
    u(Mass, "斤", "斤", 0.5, &["市斤"]),
    u(Mass, "两", "两", 0.05, &[]),
    Unit { cat: Temp, sym: "°C", zh: "摄氏度", factor: 1.0, offset: 273.15, names: &["c", "celsius", "centigrade", "摄氏"] },
    Unit { cat: Temp, sym: "°F", zh: "华氏度", factor: 5.0 / 9.0, offset: 459.67 * 5.0 / 9.0, names: &["f", "fahrenheit", "华氏"] },
    Unit { cat: Temp, sym: "K", zh: "开尔文", factor: 1.0, offset: 0.0, names: &["kelvin", "kelvins", "开"] },
    u(Time, "ms", "毫秒", 1e-3, &["msec", "millisecond", "milliseconds"]),
    u(Time, "s", "秒", 1.0, &["sec", "secs", "second", "seconds"]),
    u(Time, "min", "分钟", 60.0, &["mins", "minute", "minutes", "分"]),
    u(Time, "h", "小时", 3600.0, &["hr", "hrs", "hour", "hours", "时"]),
    u(Time, "d", "天", 86_400.0, &["day", "days", "日"]),
    u(Time, "wk", "周", 604_800.0, &["week", "weeks", "星期"]),
    u(Time, "mo", "月", 30.4375 * 86_400.0, &["month", "months", "个月"]),
    u(Time, "yr", "年", 365.25 * 86_400.0, &["y", "yrs", "year", "years"]),
    u(Area, "mm²", "平方毫米", 1e-6, &["mm2", "sqmm"]),
    u(Area, "cm²", "平方厘米", 1e-4, &["cm2", "sqcm"]),
    u(Area, "m²", "平方米", 1.0, &["m2", "sqm"]),
    u(Area, "km²", "平方公里", 1e6, &["km2", "sqkm", "平方千米"]),
    u(Area, "ha", "公顷", 1e4, &["hectare", "hectares"]),
    u(Area, "acre", "英亩", 4_046.856_422_4, &["acres", "ac"]),
    u(Area, "ft²", "平方英尺", 0.092_903_04, &["ft2", "sqft"]),
    u(Area, "in²", "平方英寸", 0.000_645_16, &["in2", "sqin"]),
    u(Area, "亩", "亩", 10_000.0 / 15.0, &["mu"]),
    u(Volume, "ml", "毫升", 1e-6, &["milliliter", "milliliters", "millilitre", "millilitres", "cc"]),
    u(Volume, "cl", "厘升", 1e-5, &["centiliter", "centiliters", "centilitre", "centilitres"]),
    u(Volume, "dl", "分升", 1e-4, &["deciliter", "deciliters", "decilitre", "decilitres"]),
    u(Volume, "l", "升", 1e-3, &["liter", "liters", "litre", "litres", "公升"]),
    u(Volume, "m³", "立方米", 1.0, &["m3"]),
    u(Volume, "gal", "加仑", 3.785_411_784e-3, &["gallon", "gallons"]),
    u(Volume, "qt", "夸脱", 9.463_529_46e-4, &["quart", "quarts"]),
    u(Volume, "pt", "品脱", 4.731_764_73e-4, &["pint", "pints"]),
    u(Volume, "cup", "杯", 2.365_882_365e-4, &["cups"]),
    u(Volume, "fl oz", "液量盎司", 2.957_352_956_25e-5, &["floz"]),
    u(Volume, "tbsp", "汤匙", 1.478_676_478_125e-5, &["tablespoon", "tablespoons"]),
    u(Volume, "tsp", "茶匙", 4.928_921_593_75e-6, &["teaspoon", "teaspoons"]),
    u(Speed, "m/s", "米/秒", 1.0, &["mps", "米每秒"]),
    u(Speed, "km/h", "公里/小时", 1.0 / 3.6, &["kmh", "kph", "kmph", "千米/小时", "公里每小时", "千米每小时"]),
    u(Speed, "mph", "英里/小时", 0.447_04, &["英里每小时"]),
    u(Speed, "kn", "节", 1852.0 / 3600.0, &["knot", "knots", "kt", "kts"]),
    u(Speed, "ft/s", "英尺/秒", 0.3048, &["fps"]),
    u(Angle, "deg", "度", PI / 180.0, &["°", "degree", "degrees"]),
    u(Angle, "rad", "弧度", 1.0, &["radian", "radians"]),
    u(Angle, "grad", "百分度", PI / 200.0, &["gon", "gradian", "gradians"]),
    u(Angle, "turn", "圈", TAU, &["turns", "rev", "revs", "revolution", "revolutions"]),
    u(Energy, "J", "焦耳", 1.0, &["joule", "joules", "焦"]),
    u(Energy, "kJ", "千焦", 1e3, &["kilojoule", "kilojoules"]),
    u(Energy, "cal", "卡", 4.184, &["calorie", "calories", "卡路里"]),
    u(Energy, "kcal", "千卡", 4184.0, &["kilocalorie", "kilocalories", "大卡"]),
    u(Energy, "Wh", "瓦时", 3600.0, &[]),
    u(Energy, "kWh", "千瓦时", 3.6e6, &["度电"]),
    u(Pressure, "Pa", "帕", 1.0, &["pascal", "pascals", "帕斯卡"]),
    u(Pressure, "hPa", "百帕", 100.0, &["hectopascal", "hectopascals"]),
    u(Pressure, "kPa", "千帕", 1e3, &["kilopascal", "kilopascals"]),
    u(Pressure, "bar", "巴", 1e5, &["bars"]),
    u(Pressure, "atm", "标准大气压", 101_325.0, &["atmosphere", "atmospheres", "大气压"]),
    u(Pressure, "psi", "psi", 6_894.757_293_168, &[]),
    u(Pressure, "mmHg", "毫米汞柱", 133.322_387_415, &[]),
    // Data (bit). Short symbols are resolved case-sensitively by `data_sym`.
    u(Data, "bit", "比特", 1.0, &["bit", "bits"]),
    u(Data, "Kb", "Kb", 1e3, &["kbit", "kilobit", "kilobits"]),
    u(Data, "Mb", "Mb", 1e6, &["mbit", "megabit", "megabits"]),
    u(Data, "Gb", "Gb", 1e9, &["gbit", "gigabit", "gigabits"]),
    u(Data, "Tb", "Tb", 1e12, &["tbit", "terabit", "terabits"]),
    u(Data, "Pb", "Pb", 1e15, &["pbit", "petabit", "petabits"]),
    u(Data, "Kib", "Kib", 1024.0, &[]),
    u(Data, "Mib", "Mib", 1_048_576.0, &[]),
    u(Data, "Gib", "Gib", 1_073_741_824.0, &[]),
    u(Data, "Tib", "Tib", 1_099_511_627_776.0, &[]),
    u(Data, "Pib", "Pib", 1_125_899_906_842_624.0, &[]),
    u(Data, "B", "字节", 8.0, &["byte", "bytes"]),
    u(Data, "KB", "KB", 8e3, &["kilobyte", "kilobytes", "千字节"]),
    u(Data, "MB", "MB", 8e6, &["megabyte", "megabytes", "兆字节"]),
    u(Data, "GB", "GB", 8e9, &["gigabyte", "gigabytes"]),
    u(Data, "TB", "TB", 8e12, &["terabyte", "terabytes"]),
    u(Data, "PB", "PB", 8e15, &["petabyte", "petabytes"]),
    u(Data, "KiB", "KiB", 8.0 * 1024.0, &["kibibyte", "kibibytes"]),
    u(Data, "MiB", "MiB", 8.0 * 1_048_576.0, &["mebibyte", "mebibytes"]),
    u(Data, "GiB", "GiB", 8.0 * 1_073_741_824.0, &["gibibyte", "gibibytes"]),
    u(Data, "TiB", "TiB", 8.0 * 1_099_511_627_776.0, &["tebibyte", "tebibytes"]),
    u(Data, "PiB", "PiB", 8.0 * 1_125_899_906_842_624.0, &["pebibyte", "pebibytes"]),
];

/// Canonical symbol for a short data unit: the prefix is case-insensitive, but a final
/// `B` means bytes and `b` bits (`MB`/`mb` megabyte, `Mb` megabit).
fn data_sym(w: &str) -> Option<String> {
    let (prefix, binary, last) = match w.as_bytes() {
        [l] => (None, false, *l),
        [p, l] => (Some(*p), false, *l),
        [p, b'i' | b'I', l] => (Some(*p), true, *l),
        _ => return None,
    };
    // All lowercase ("gb", "mb", "kib") is how people casually write bytes; only a capital
    // prefix with a small b ("Mb", "Gb") means bits.
    let casual = prefix.is_some_and(|p| p.is_ascii_lowercase());
    let byte = match last {
        b'B' => true,
        b'b' => casual,
        _ => return None,
    };
    let p = match prefix.map(|p| p.to_ascii_uppercase()) {
        None => "",
        Some(b'K') => "K",
        Some(b'M') => "M",
        Some(b'G') => "G",
        Some(b'T') => "T",
        Some(b'P') => "P",
        Some(_) => return None,
    };
    Some(match (p, binary, byte) {
        ("", _, false) => "bit".into(),
        (p, bin, byte) => format!("{p}{}{}", if bin { "i" } else { "" }, if byte { "B" } else { "b" }),
    })
}

fn find_unit(w: &str) -> Option<&'static Unit> {
    if let Some(sym) = data_sym(w) {
        return UNITS.iter().find(|u| u.cat == Data && u.sym == sym);
    }
    UNITS.iter().find(|u| {
        (u.cat != Data && u.sym.eq_ignore_ascii_case(w))
            || u.zh.eq_ignore_ascii_case(w)
            || u.names.iter().any(|n| n.eq_ignore_ascii_case(w))
    })
}

/// A unit spelled by a whole token slice: `km`, `°`, `°C`, `km/h`.
fn unit_of(t: &[Tok]) -> Option<&'static Unit> {
    match t {
        [Tok::Ident(w)] => find_unit(w),
        [Tok::Op('°')] => find_unit("°"),
        [Tok::Op('°'), Tok::Ident(w)] => find_unit(&format!("°{w}")),
        [Tok::Ident(a), Tok::Op('/'), Tok::Ident(b)] => find_unit(&format!("{a}/{b}")),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Output

/// At most `sig` significant digits, no trailing zeros, no `-0`; integers below 1e15 plain,
/// very large or tiny magnitudes as `1.23456789e20`.
fn fmt_num(v: f64, sig: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if v.fract() == 0.0 && a < 1e15 {
        return format!("{}", v as i64);
    }
    if a >= 1e15 || a < 1e-6 {
        let s = format!("{:.*e}", sig - 1, v);
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        return format!("{}e{exp}", trim_zeros(mantissa));
    }
    let decimals = (sig as i32 - 1 - a.log10().floor() as i32).max(0) as usize;
    let s = format!("{v:.decimals$}");
    match trim_zeros(&s) {
        "-0" => "0".into(),
        t => t.into(),
    }
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s }
}

// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> Option<Answer> {
        evaluate(s, NumberFormat::Dot)
    }

    #[track_caller]
    fn comma(input: &str, expected: &str) {
        assert_eq!(evaluate(input, NumberFormat::Comma).map(|a| a.value).as_deref(), Some(expected), "input {input:?}");
    }

    #[test]
    fn decimal_comma() {
        comma("1,5 + 1", "2,5");
        comma("max(1,5; 2)", "2");
        comma("max(1,5;2,5)", "2,5");
        comma("1.000 * 1", "1");
        comma("1.5 * 2", "3");
        comma(",5 + ,5", "1");
        comma("10/4", "2,5");
        comma("1e20*1,23456789", "1,23456789e20");
        comma("10 km to mi", "6,213711922 mi");
        comma("1,5 km in m", "1500 m");
        comma("255 to hex", "0xFF");
        let a = evaluate("1/4", NumberFormat::Comma).unwrap();
        assert_eq!(a.copy, "0,25");
        assert_eq!(evaluate("1,5", NumberFormat::Comma), None); // a bare number is a search
        assert_eq!(evaluate("max(1, 2)", NumberFormat::Comma), None);
    }

    #[test]
    fn every_typed_prefix_is_safe_with_a_decimal_comma() {
        for s in ["max(1,5; sqrt(16); 2pi)!", "1,5e-3 mod 7", "1,5 GiB in MB", ",5;,;1,,2", "round(3,14159; 2) ^ -1"] {
            for (i, _) in s.char_indices() {
                let _ = evaluate(&s[..i], NumberFormat::Comma);
                let _ = evaluate(&s[i..], NumberFormat::Comma);
            }
        }
    }
    fn val(s: &str) -> Option<String> {
        ev(s).map(|a| a.value)
    }

    #[track_caller]
    fn ok(input: &str, expected: &str) {
        assert_eq!(val(input).as_deref(), Some(expected), "input {input:?}");
    }

    #[track_caller]
    fn none(input: &str) {
        assert_eq!(ev(input), None, "input {input:?} should not be a calculation");
    }

    #[test]
    fn old_cases() {
        ok("1+2*3", "7");
        ok("(1+2)*3", "9");
        ok("2^10", "1024");
        ok("10/4", "2.5");
        ok("-3+1", "-2");
        ok("1,000*2", "2000");
        none("42");
        none("file-1");
        none("1/0");
    }

    #[test]
    fn answer_fields_for_plain_math() {
        crate::i18n::set_test_language(crate::i18n::Lang::Zh);
        let a = ev("6*7").unwrap();
        assert_eq!(a, Answer { value: "42".into(), copy: "42".into(), detail: "计算器".into() });
    }

    #[test]
    fn operators_and_precedence() {
        ok("2**10", "1024");
        ok("2^3^2", "512");
        ok("-2^2", "-4");
        ok("2^-1", "0.5");
        ok("6×7", "42");
        ok("84÷2", "42");
        ok("+5*2", "10");
        ok("--3*1", "3");
        ok("1 + 2 * 3 - 4 / 2", "5");
        ok("5−3", "2");
        ok("10 mod 3", "1");
        ok("10 % 3", "1");
        ok("10%3", "1");
    }

    #[test]
    fn percent() {
        ok("20% of 150", "30");
        ok("50%", "0.5");
        ok("200 * 10%", "20");
        ok("(50%)*2", "1");
        ok("100 + 10%", "100.1");
    }

    #[test]
    fn factorial() {
        ok("5!", "120");
        ok("0!", "1");
        ok("3!+1", "7");
        ok("170!", "7.25741561531e306");
        none("171!");
        none("2.5!");
        none("(-1)!");
    }

    #[test]
    fn implicit_multiplication() {
        ok("2pi", "6.28318530718");
        ok("2(3+4)", "14");
        ok("(1+2)(3+4)", "21");
        ok("3 sqrt(4)", "6");
        ok("2 pi^2", "19.7392088022");
        none("2 3");
    }

    #[test]
    fn bitwise() {
        ok("0xFF & 0x0F", "15");
        ok("6 | 1", "7");
        ok("6 xor 3", "5");
        ok("1 << 10", "1024");
        ok("1024 >> 2", "256");
        ok("5 & 3 + 1", "4");
        none("1.5 & 1");
        none("1 << 64");
    }

    #[test]
    fn number_forms() {
        ok(".5 + .5", "1");
        ok("1e3 * 2", "2000");
        ok("2.5E-4 * 4", "0.001");
        ok("0xFF + 1", "256");
        ok("0b1010 + 1", "11");
        ok("0o17 + 1", "16");
        ok("1,000,000 / 4", "250000");
        ok("1,000.5 * 2", "2001");
        ok("max(1,2)", "2");
        ok("max(1,000,2)", "2"); // inside arguments a comma always separates
        none("1,2");
        none("1,0000 + 1");
    }

    #[test]
    fn full_width_and_whitespace() {
        ok("１２＋３", "15");
        ok("（１＋２）＊３", "9");
        ok("２×３", "6");
        ok("１２＋３＝", "15");
        ok("  1 +\t2  ", "3");
        ok("12+3=", "15");
        ok("12 + 3 =", "15");
    }

    #[test]
    fn constants() {
        ok("tau/2", "3.14159265359");
        ok("phi*2", "3.2360679775");
        ok("e^1", "2.71828182846");
        ok("π*2", "6.28318530718");
        ok("2τ", "12.5663706144");
        ok("φ^2", "2.61803398875");
        ok("PI*2", "6.28318530718");
        ok("e^pi", "23.1406926328");
    }

    #[test]
    fn functions() {
        ok("sqrt(16)", "4");
        ok("cbrt(27)", "3");
        ok("abs(-5)", "5");
        ok("ln(e)", "1");
        ok("log(1000)", "3");
        ok("log2(8)", "3");
        ok("log(8, 2)", "3");
        ok("exp(1)", "2.71828182846");
        ok("sin(30°)", "0.5");
        ok("sin(30deg)", "0.5");
        ok("sin(30 deg)", "0.5");
        ok("sin(pi)", "0");
        ok("cos(pi)", "-1");
        ok("tan(45°)", "1");
        ok("asin(1)", "1.57079632679");
        ok("acos(1)", "0");
        ok("atan(1)*4", "3.14159265359");
        ok("atan2(1, 1)", "0.785398163397");
        ok("sinh(0)", "0");
        ok("cosh(0)", "1");
        ok("tanh(1)", "0.761594155956");
        ok("floor(3.7)", "3");
        ok("ceil(3.2)", "4");
        ok("round(2.5)", "3");
        ok("round(3.14159, 2)", "3.14");
        ok("min(3, 1, 2)", "1");
        ok("max(4, 9, 2, 7)", "9");
        ok("pow(2, 10)", "1024");
        ok("gcd(12, 18)", "6");
        ok("lcm(4, 6)", "12");
        ok("hypot(3, 4)", "5");
        ok("deg(pi)", "180");
        ok("rad(180)", "3.14159265359");
        ok("SQRT(16)", "4");
        ok("Sin(0)+1", "1");
        ok("sqrt 16", "4");
        ok("sqrt(16", "4");
        none("sqrt(-1)");
        none("ln(0)");
        none("tan(90°)");
        none("max()");
        none("pow(2)");
    }

    #[test]
    fn formatting() {
        ok("0.1+0.2", "0.3");
        ok("0.1+0.2-0.3", "0");
        ok("1/3", "0.333333333333");
        ok("2/3", "0.666666666667");
        ok("1e20*1.23456789", "1.23456789e20");
        ok("2^50", "1.12589990684e15");
        ok("999999999999*1000", "999999999999000");
        ok("100000*100000", "10000000000");
        ok("1/1000000", "0.000001");
        ok("1/10000000", "1e-7");
        ok("-0*5", "0");
        ok("-1.5*2", "-3");
        assert_eq!(fmt_num(-0.0, 12), "0");
        assert_eq!(fmt_num(6.213_711_922_373_34, 10), "6.213711922");
    }

    #[test]
    fn base_conversion() {
        crate::i18n::set_test_language(crate::i18n::Lang::Zh);
        let a = ev("255 to hex").unwrap();
        assert_eq!(a, Answer { value: "0xFF".into(), copy: "0xFF".into(), detail: "进制转换 · 十六进制".into() });
        ok("0xff to dec", "255");
        ok("0xff in decimal", "255");
        assert_eq!(ev("0xff to dec").unwrap().detail, "进制转换 · 十进制");
        ok("10 to bin", "0b1010");
        ok("10 to binary", "0b1010");
        ok("8 to oct", "0o10");
        ok("0o17 to hex", "0xF");
        ok("0b1010 to dec", "10");
        ok("255 转十六进制", "0xFF");
        ok("255转16进制", "0xFF");
        ok("10 转二进制", "0b1010");
        ok("0xff + 1 to bin", "0b100000000");
        ok("-255 to hex", "-0xFF");
        none("1.5 to hex");
        none("hex");
        none("to hex");
    }

    #[test]
    fn unit_conversion_fields() {
        crate::i18n::set_test_language(crate::i18n::Lang::Zh);
        let a = ev("10 km to mi").unwrap();
        assert_eq!(a.value, "6.213711922 mi");
        assert_eq!(a.copy, "6.213711922");
        assert_eq!(a.detail, "单位换算 · 公里 → 英里");
        let t = ev("100 f to c").unwrap();
        assert_eq!(t.value, "37.77777778 °C");
        assert_eq!(t.detail, "单位换算 · 华氏度 → 摄氏度");
        assert_eq!(ev("1 psi to pa").unwrap().detail, "单位换算 · psi → 帕");
        crate::i18n::set_test_language(crate::i18n::Lang::En);
        assert_eq!(ev("10 km to mi").unwrap().detail, "Unit conversion · km → mi");
        crate::i18n::set_test_language(crate::i18n::Lang::Nl);
        assert_eq!(ev("255 to hex").unwrap().detail, "Talstelsel omrekenen · hexadecimaal");
    }

    #[test]
    fn length_mass() {
        ok("5ft in cm", "152.4 cm");
        ok("5 in in cm", "12.7 cm");
        ok("10 cm to in", "3.937007874 in");
        ok("1 mi to km", "1.609344 km");
        ok("1 nmi to km", "1.852 km");
        ok("6 feet to meters", "1.8288 m");
        ok("1 m to ft", "3.280839895 ft");
        ok("3尺转米", "1 m");
        ok("10公里转英里", "6.213711922 mi");
        ok("1 kilometre to metres", "1000 m");
        ok("1 kg to lb", "2.204622622 lb");
        ok("2 pounds to kilograms", "0.90718474 kg");
        ok("1斤 to g", "500 g");
        ok("1 公斤 to 斤", "2 斤");
        ok("1 两 to g", "50 g");
        ok("16 oz to lb", "1 lb");
        ok("1 t to kg", "1000 kg");
        ok("1 st to lb", "14 lb");
        ok("1+1 km to m", "2000 m");
        ok("10 km = mi", "6.213711922 mi");
        ok("10 km 换成 mi", "6.213711922 mi");
    }

    #[test]
    fn temperature() {
        ok("-40 c to f", "-40 °F");
        ok("0 c to k", "273.15 K");
        ok("32 f to c", "0 °C");
        ok("100 celsius to fahrenheit", "212 °F");
        ok("100°F to °C", "37.77777778 °C");
        ok("21.1 ℃ to ℉", "69.98 °F");
        ok("100华氏度转摄氏度", "37.77777778 °C");
        ok("300 kelvin to celsius", "26.85 °C");
    }

    #[test]
    fn data() {
        ok("1.5 GB to MB", "1500 MB");
        ok("1 MB to Mb", "8 Mb");
        ok("1 Mb to MB", "0.125 MB");
        ok("1 Mb to MB", "0.125 MB");
        ok("1.5 gb to mb", "1500 MB");
        ok("1 gib to mib", "1024 MiB");
        ok("1 GiB to MB", "1073.741824 MB");
        ok("1 TB to GiB", "931.3225746 GiB");
        ok("8 bit to B", "1 B");
        ok("1 byte to bits", "8 bit");
        ok("1 gigabyte to megabytes", "1000 MB");
        ok("2048 KiB to MiB", "2 MiB");
        ok("1 字节 to bit", "8 bit");
    }

    #[test]
    fn time_area_volume() {
        ok("3h in min", "180 min");
        ok("2 hours to minutes", "120 min");
        ok("90 min to h", "1.5 h");
        ok("1 week to days", "7 d");
        ok("1 year to days", "365.25 d");
        ok("1 month to d", "30.4375 d");
        ok("1 天 to 小时", "24 h");
        ok("1500 ms to s", "1.5 s");
        ok("1 亩 to m2", "666.6666667 m²");
        ok("1亩转平方米", "666.6666667 m²");
        ok("1 ha to acre", "2.471053815 acre");
        ok("1 km2 to ha", "100 ha");
        ok("10 sqft to m2", "0.9290304 m²");
        ok("1 公顷 to 亩", "15 亩");
        ok("2 l to gal", "0.5283441047 gal");
        ok("1 cup to ml", "236.5882365 ml");
        ok("1 gal to l", "3.785411784 l");
        ok("1 tbsp to tsp", "3 tsp");
        ok("1 m3 to l", "1000 l");
        ok("500 毫升 to 升", "0.5 l");
    }

    #[test]
    fn speed_angle_energy_pressure() {
        ok("60 mph to km/h", "96.56064 km/h");
        ok("10 m/s to km/h", "36 km/h");
        ok("100 kmh to mph", "62.13711922 mph");
        ok("1 knot to km/h", "1.852 km/h");
        ok("180 deg to rad", "3.141592654 rad");
        ok("90° to rad", "1.570796327 rad");
        ok("1 turn to deg", "360 deg");
        ok("2 pi rad to deg", "360 deg");
        ok("100 grad to deg", "90 deg");
        ok("1 kcal to kJ", "4.184 kJ");
        ok("1 kwh to j", "3600000 J");
        ok("1 千卡 to 卡", "1000 cal");
        ok("1 atm to kpa", "101.325 kPa");
        ok("1 bar to psi", "14.50377377 psi");
        ok("760 mmhg to atm", "1.000000142 atm");
    }

    #[test]
    fn conversion_negatives() {
        none("10 km to kg");
        none("1 kb to kg");
        none("10 km");
        none("5 in");
        none("km to mi");
        none("10 km to");
        none("how to cook rice");
        none("2 in 1 laptop");
        none("1 to 2");
        none("10 parsec to km");
    }

    #[test]
    fn not_math() {
        for s in [
            "", "   ", "=", "42", "1,000", "3.14", "1e3", "0xff", "-5", "(5)", "e", "pi", "π", "PI",
            "km", "mi", "log", "max", "sin", "file-1", "v2", "report 2023", "2023-01-05", "2023-01",
            "2023/01/05", "5/1/2023", "1.2.3", "192.168.1.1", "1/0", "0/0", "10^400", "hello world",
            "c++", "C:\\Users", "notepad", "30°", "e e", "a+b", "x2", "mp3", "4k", "3d", "1080p",
            "Tom & Jerry", "1:30", "E-1", "e-mail", "sin e", "office 365", "windows 11", "2 x 3",
            "((((((((((((((((((((((((((((((((((1))))))))))))))))))))))))))))))))))",
        ] {
            none(s);
        }
        none(&"1+".repeat(200));
    }

    #[test]
    fn dates_but_math_nearby() {
        none("2023-1"); // year-month
        ok("2023-100", "1923");
        ok("12-5", "7");
        ok("10/4", "2.5");
        ok("2023 - 01 - 05", "2017");
    }

    #[test]
    fn every_typed_prefix_is_safe() {
        let inputs = [
            "（１＋２）×３÷4 − 5%", "0xff + 0b1 << 2 to bin", "10公里转英里", "100°F to °C",
            "max(1,000, sqrt(16), 2pi)!", "1,000,000.5e-3 mod 7", "60 mph to km/h", "1 亩 to m2",
            "255 转十六进制", "20% of 150 =", "log(8, 2) ^ -1", "1.5 GiB in MB", "℃℉°ºπτφ",
        ];
        for s in inputs {
            for (i, _) in s.char_indices() {
                let _ = ev(&s[..i]);
                let _ = ev(&s[i..]);
            }
        }
    }

    #[test]
    fn speed_sanity() {
        let inputs = [
            "1+2*3", "10 km to mi", "notepad", "report 2023", "sin(30°)", "255 to hex",
            "2023-01-05", "100 f to c", "1,000,000 * 2", "how to cook rice",
        ];
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            for s in inputs {
                std::hint::black_box(ev(std::hint::black_box(s)));
            }
        }
        let elapsed = start.elapsed();
        assert!(elapsed.as_millis() < 200, "10,000 evaluations took {elapsed:?}");
    }
}
