//! Sums typed into search: also shares ("15% of 80"), functions, units ("3 km in miles") and money ("100 usd in eur").

use crate::hub::Value;
use crate::{helper, json, sources};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// The answer to an expression with at least one operator, or `None`.
pub fn solve(text: &str) -> Option<String> {
    let q = said(text.trim().trim_end_matches('=').trim().to_lowercase());
    if let Some(a) = figures(&q) {
        return Some(a);
    }
    if !q.chars().any(|c| c.is_ascii_digit()) {
        // "usd to aud" asks for one of them.
        return convert(&format!("1 {q}"));
    }
    if let Some(a) = convert(&q) {
        return Some(a);
    }
    // "15% of 80" and "20% off 80".
    for (word, off) in [("% of ", false), ("% off ", true)] {
        if let Some((share, whole)) = q.split_once(word) {
            let (s, w) = (sum(share, true)? / 100.0, sum(whole, true)?);
            return Some(show(if off { w * (1.0 - s) } else { w * s }));
        }
    }
    // While it is still being typed, it is what there is of it: "12*3+", "(12+3".
    let begun = || {
        let t = q.trim_end_matches(|c: char| c.is_whitespace() || "+-*/^x×÷(".contains(c));
        let open = t.matches('(').count().saturating_sub(t.matches(')').count());
        (t.len() < q.len() || open > 0).then(|| t.to_string() + &")".repeat(open))
    };
    let answer = |q: &str| sum(q, false).map(|v| if v.abs() < 1e15 { show(v) } else { large(q, v) });
    answer(&q).or_else(|| begun().and_then(|t| answer(&t)))
}

/// A sum as people say it: "10 plus 5", "20 percent of 150", "sqrt 144", "5 squared".
fn said(q: String) -> String {
    if !q.contains(|c: char| c.is_ascii_digit()) {
        return q;
    }
    let mut q = q.replace("**", "^");
    for (word, sign) in [
        (" plus ", "+"),
        (" minus ", "-"),
        (" times ", "*"),
        (" multiplied by ", "*"),
        (" divided by ", "/"),
        (" mod ", "%"),
        (" percent", "%"),
        (" squared", "^2"),
        (" cubed", "^3"),
        ("the square root of ", "sqrt "),
        ("square root of ", "sqrt "),
    ] {
        if q.contains(word) {
            q = q.replace(word, sign);
        }
    }
    match q.strip_prefix("sqrt ").filter(|r| !r.starts_with('(')) {
        Some(r) => format!("sqrt({r})"),
        None => q,
    }
}

/// Numbers written in another way, and shares asked for the other way round: "0xff", "255 in hex", "80 is what percent of 200".
fn figures(q: &str) -> Option<String> {
    let whole = |s: &str| {
        let s = s.trim();
        s.strip_prefix("0x")
            .map(|h| u64::from_str_radix(h, 16).ok())
            .or_else(|| s.strip_prefix("0b").map(|b| u64::from_str_radix(b, 2).ok()))
            .unwrap_or_else(|| s.parse().ok())
    };
    if let Some((n, to)) = [" in ", " to ", " as "].iter().find_map(|w| q.split_once(w)) {
        match to.trim() {
            "hex" | "hexadecimal" => return whole(n).map(|n| format!("0x{n:x}")),
            "binary" | "bin" => return whole(n).map(|n| format!("0b{n:b}")),
            "decimal" | "dec" => return whole(n).map(|n| n.to_string()),
            _ => {}
        }
    }
    if q.len() > 2 && (q.starts_with("0x") || q.starts_with("0b")) {
        return whole(q).map(|n| n.to_string());
    }
    let (a, b) = q.split_once(" is what% of ").or(q.split_once(" as a% of "))?;
    Some(format!("{}%", short(sum(a, true)? / sum(b, true)? * 100.0)))
}

/// `alone` accepts a bare number too.
fn sum(text: &str, alone: bool) -> Option<f64> {
    let t = plain(text);
    let works = t.chars().skip(1).any(|c| "+-*/^%x×÷(!".contains(c));
    if !(alone || works) {
        return None;
    }
    let chars: Vec<char> = t.chars().collect();
    let mut p = Sum { t: &chars, i: 0, depth: 0 };
    let v = p.add()?;
    (p.i == chars.len() && v.is_finite()).then_some(v)
}

/// A number with more figures than a float holds: to the last one if it is whole, or else marked as rounded.
fn large(q: &str, v: f64) -> String {
    let t: Vec<char> = plain(q).chars().collect();
    let mut p = Whole { t: &t, i: 0 };
    match p.add().filter(|_| p.i == t.len()) {
        Some(n) => n.to_string(),
        None => format!("≈ {}", format!("{v:.9e}").replacen('e', " × 10^", 1)),
    }
}

/// The same rules as `Sum`, for whole numbers alone. Gives up on anything else, and on what is too large for it.
struct Whole<'a> {
    t: &'a [char],
    i: usize,
}

impl Whole<'_> {
    fn next(&mut self, any: &str) -> Option<char> {
        let c = self.t.get(self.i).copied().filter(|c| any.contains(*c))?;
        self.i += 1;
        Some(c)
    }
    fn add(&mut self) -> Option<i128> {
        let mut v = self.multiply()?;
        while let Some(c) = self.next("+-") {
            let r = self.multiply()?;
            v = if c == '+' { v.checked_add(r)? } else { v.checked_sub(r)? };
        }
        Some(v)
    }
    fn multiply(&mut self) -> Option<i128> {
        let mut v = self.power()?;
        while let Some(c) = self.next("*x×/÷%") {
            let r = self.power()?;
            v = match c {
                '/' | '÷' => v.checked_div(r).filter(|n| n * r == v)?,
                '%' => v.checked_rem(r)?,
                _ => v.checked_mul(r)?,
            };
        }
        Some(v)
    }
    fn power(&mut self) -> Option<i128> {
        if self.next("-").is_some() {
            return self.power()?.checked_neg();
        }
        let v = self.atom()?;
        if self.next("^").is_none() {
            return Some(v);
        }
        v.checked_pow(self.power()?.try_into().ok()?)
    }
    fn atom(&mut self) -> Option<i128> {
        if self.next("(").is_some() {
            let v = self.add()?;
            return self.next(")").map(|_| v);
        }
        let from = self.i;
        while self.next("0123456789").is_some() {}
        self.t[from..self.i].iter().collect::<String>().parse().ok()
    }
}

/// Without spaces. A comma between one to three digits and exactly three more sets thousands apart, as in 12,500; any
/// other is a decimal point, as in 0,125.
fn plain(text: &str) -> String {
    let c: Vec<char> = text.chars().filter(|c| !c.is_whitespace() && *c != '$').collect();
    let digits = |from: usize| c[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let thousands = |i: usize| {
        let before = c[..i].iter().rev().take_while(|c| c.is_ascii_digit()).count();
        let first = i == before || c[i - before - 1] != ',';
        digits(i + 1) == 3 && (1..=3).contains(&before) && !(first && c[i - before] == '0')
    };
    c.iter()
        .enumerate()
        .filter_map(|(i, v)| {
            if *v != ',' {
                Some(*v)
            } else if thousands(i) {
                None
            } else {
                Some('.')
            }
        })
        .collect()
}

fn show(v: f64) -> String {
    let r = (v * 1e10).round() / 1e10;
    if r == r.trunc() && r.abs() < 1e15 { format!("{r:.0}") } else { format!("{r}") }
}

// ---- units ----

/// Names of a unit, what it measures, and how much of the first unit of its kind it is.
const UNITS: &[(&str, char, f64)] = &[
    ("m|metre|metres|meter|meters", 'l', 1.0),
    ("km|kilometre|kilometres|kilometer|kilometers|kms", 'l', 1000.0),
    ("cm|centimetre|centimetres|centimeter|centimeters", 'l', 0.01),
    ("mm|millimetre|millimetres|millimeter|millimeters", 'l', 0.001),
    ("mi|mile|miles", 'l', 1609.344),
    ("yd|yard|yards", 'l', 0.9144),
    ("ft|foot|feet", 'l', 0.3048),
    ("in|inch|inches|\"", 'l', 0.0254),
    ("kg|kilo|kilos|kilogram|kilograms|kgs", 'm', 1.0),
    ("g|gram|grams", 'm', 0.001),
    ("mg|milligram|milligrams", 'm', 1e-6),
    ("t|tonne|tonnes", 'm', 1000.0),
    ("lb|lbs|pound|pounds", 'm', 0.45359237),
    ("oz|ounce|ounces", 'm', 0.028349523125),
    ("st|stone", 'm', 6.35029318),
    ("l|litre|litres|liter|liters", 'v', 1.0),
    ("ml|millilitre|millilitres|milliliter|milliliters", 'v', 0.001),
    ("gal|gallon|gallons", 'v', 3.785411784),
    ("cup|cups", 'v', 0.25),
    ("pt|pint|pints", 'v', 0.473176473),
    ("tbsp|tablespoon|tablespoons", 'v', 0.02),
    ("tsp|teaspoon|teaspoons", 'v', 0.005),
    ("s|sec|second|seconds", 't', 1.0),
    ("ms|millisecond|milliseconds", 't', 0.001),
    ("min|mins|minute|minutes", 't', 60.0),
    ("h|hr|hrs|hour|hours", 't', 3600.0),
    ("day|days|d", 't', 86400.0),
    ("week|weeks", 't', 604800.0),
    ("month|months", 't', 2629800.0),
    ("year|years", 't', 31557600.0),
    ("b|byte|bytes", 'd', 1.0),
    ("kb", 'd', 1e3),
    ("mb", 'd', 1e6),
    ("gb", 'd', 1e9),
    ("tb", 'd', 1e12),
    ("kib", 'd', 1024.0),
    ("mib", 'd', 1048576.0),
    ("gib", 'd', 1073741824.0),
    ("tib", 'd', 1099511627776.0),
    ("bit|bits", 'd', 0.125),
    ("mbit|mbits", 'd', 125000.0),
    ("gbit|gbits", 'd', 1.25e8),
    ("mb/s", 'r', 1e6),
    ("mbps|mbit/s", 'r', 125000.0),
    ("gb/s", 'r', 1e9),
    ("gbps|gbit/s", 'r', 1.25e8),
    ("kb/s", 'r', 1000.0),
    ("kbps", 'r', 125.0),
    ("km/h|kph|kmh", 's', 1.0 / 3.6),
    ("mph", 's', 0.44704),
    ("m/s", 's', 1.0),
    ("knot|knots|kn", 's', 0.514444444),
    ("m2|sqm|m²", 'a', 1.0),
    ("ha|hectare|hectares", 'a', 1e4),
    ("acre|acres", 'a', 4046.8564224),
    ("sqft|ft2|ft²", 'a', 0.09290304),
    ("km2|km²", 'a', 1e6),
    ("c|°c|celsius", 'T', 0.0),
    ("f|°f|fahrenheit", 'T', 1.0),
    ("k|kelvin", 'T', 2.0),
];

fn unit(name: &str) -> Option<(char, f64, &'static str)> {
    let name = name.trim_start_matches("degrees ").trim_start_matches("degree ");
    UNITS.iter().find(|u| u.0.split('|').any(|n| n == name)).map(|u| (u.1, u.2, u.0.split('|').next().unwrap()))
}

/// Money that needs no "to": "100 usd", "usd aud", "100 usd aud". Without the other currency it is ours.
fn exchange(q: &str) -> Option<String> {
    let known = [
        "usd", "eur", "gbp", "jpy", "nzd", "cad", "chf", "cny", "inr", "sgd", "hkd", "krw", "thb", "idr", "sek", "nok",
        "dkk", "aud",
    ];
    let at = q.rfind(|c: char| c.is_ascii_digit()).map_or(0, |i| i + 1);
    let (n, rest) = (if at == 0 { "1" } else { &q[..at] }, q[at..].trim());
    let code = |s: &str| money(s).filter(|c| known.contains(&&c.to_lowercase()[..]));
    if let Some((a, b)) = rest.split_once(' ').filter(|(a, b)| code(a).is_some() && code(b).is_some()) {
        return convert(&format!("{n} {a} to {b}"));
    }
    // A name alone, such as "pound", is not a question yet.
    if at == 0 && !["usd", "eur", "gbp"].contains(&rest) || rest.starts_with("pound") {
        return None;
    }
    let from = code(rest)?;
    convert(&format!("{n} {rest} to {}", if from == "AUD" { "usd" } else { "aud" }))
}

fn convert(q: &str) -> Option<String> {
    let Some((left, to)) = [" in ", " to ", " as "].iter().filter_map(|w| q.rsplit_once(w)).max_by_key(|p| p.0.len())
    else {
        return exchange(q.strip_prefix("1 ").filter(|r| !r.contains(|c: char| c.is_ascii_digit())).unwrap_or(q));
    };
    let to = to.trim();
    // The number ends where the unit begins.
    let left = left.trim();
    let at = left.rfind(|c: char| c.is_ascii_digit() || c == ')').map_or(0, |i| i + 1);
    let mut from = left[at..].trim();
    let mut number = &left[..at];
    if from.is_empty() && number.starts_with(['$', '€', '£']) {
        from = &number[..number.chars().next()?.len_utf8()];
        number = &number[from.len()..];
    }
    // "2 m2": the digit belongs to the unit.
    let whole = left.split_once(' ').filter(|(n, u)| unit(u.trim()).is_some() && sum(n, true).is_some());
    let (number, from) = whole.map_or((number, from), |(n, u)| (n, u.trim()));
    // "5'11" and "5 ft 11".
    let length = unit(to).is_some_and(|u| Some(u.0) == unit("in").map(|i| i.0));
    let (v, from) = match feet(left).filter(|_| length) {
        Some(v) => (v, "in"),
        None => (sum(number, true)?, from),
    };
    if let (Some(a), Some(b)) = (unit(from), unit(to)) {
        if a.0 != b.0 {
            return None;
        }
        let r = if a.0 == 'T' {
            let kelvin = match a.1 as u8 {
                0 => v + 273.15,
                1 => (v - 32.0) / 1.8 + 273.15,
                _ => v,
            };
            match b.1 as u8 {
                0 => kelvin - 273.15,
                1 => (kelvin - 273.15) * 1.8 + 32.0,
                _ => kelvin,
            }
        } else {
            v * a.1 / b.1
        };
        let sign = if a.0 == 'r' {
            b.2.replacen("b/s", "B/s", 1).replacen('m', "M", 1).replacen('g', "G", 1)
        } else if a.0 == 'T' && b.1 < 2.0 {
            format!("°{}", b.2.to_uppercase())
        } else if b.0 == 'd' && !b.2.contains("bit") {
            b.2.to_uppercase().replace("IB", "iB")
        } else {
            b.2.to_string()
        };
        return Some(format!("{} {sign}", short(r)));
    }
    let (a, b) = (money(from)?, money(to)?);
    RATES.with_borrow_mut(|r| {
        let r = r.get_or_insert_with(rates);
        Some(format!("{:.2} {b}", v / r.get(&a)? * r.get(&b)?))
    })
}

/// A height as people say it, in inches.
fn feet(text: &str) -> Option<f64> {
    let (feet, inches) = ["'", "ft", "feet", "foot"].iter().find_map(|w| text.split_once(w))?;
    let inches = ["\"", "inches", "inch", "in"].iter().find_map(|w| inches.strip_suffix(w)).unwrap_or(inches).trim();
    let feet: f64 = feet.trim().parse().ok()?;
    // Without inches the unit says it all.
    Some(feet * 12.0 + if inches.is_empty() { 0.0 } else { inches.parse::<f64>().ok()? })
}

/// Six figures are more than anyone reads.
fn short(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let places = (5 - v.abs().log10().floor() as i32).clamp(0, 12);
    let k = 10f64.powi(places);
    show((v * k).round() / k)
}

// ---- money ----

const RATE_FILE: &str = "rates.json";

thread_local! {
    /// How much of each currency a US dollar buys, while search is open.
    static RATES: RefCell<Option<HashMap<String, f64>>> = const { RefCell::new(None) };
}

fn money(name: &str) -> Option<String> {
    let code = match name.trim() {
        "$" | "dollar" | "dollars" | "aussie dollars" | "australian dollars" => "aud",
        "us dollar" | "us dollars" | "american dollars" | "us$" => "usd",
        "nz dollars" | "new zealand dollars" => "nzd",
        "canadian dollars" => "cad",
        "rupees" => "inr",
        "€" | "euro" | "euros" => "eur",
        "£" | "quid" | "pound" | "pounds" => "gbp",
        "yen" => "jpy",
        n if n.len() == 3 && n.bytes().all(|b| b.is_ascii_alphabetic()) => n,
        _ => return None,
    };
    Some(code.to_uppercase())
}

fn rates() -> HashMap<String, f64> {
    let text = std::fs::read_to_string(helper::cache().join(RATE_FILE)).unwrap_or_default();
    let Some(Value::Map(m)) = json::parse(&text) else { return HashMap::new() };
    match m.into_iter().find(|e| e.0 == "rates") {
        Some((_, Value::Map(r))) => {
            r.into_iter().filter_map(|(k, v)| if let Value::Num(n) = v { Some((k, n)) } else { None }).collect()
        }
        _ => HashMap::new(),
    }
}

/// Lets go of the rates, and has them fetched anew once a day.
pub fn rest() {
    RATES.set(None);
    let old = std::fs::metadata(helper::cache().join(RATE_FILE))
        .and_then(|m| m.modified())
        .map_or(true, |t| t.elapsed().unwrap_or_default() > Duration::from_secs(72_000));
    if old {
        // On its own, as a bad connection may take many seconds, and the volume must not wait for it.
        static BUSY: AtomicBool = AtomicBool::new(false);
        if BUSY.swap(true, Relaxed) {
            return;
        }
        let started = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
            if let Some((_, Value::Text(body))) =
                sources::http("https://open.er-api.com/v6/latest/USD").into_iter().find(|v| v.0 == "body")
            {
                if body.contains("\"rates\"") {
                    let _ = helper::keep(RATE_FILE, body.as_bytes());
                }
            }
            BUSY.store(false, Relaxed);
        });
        if started.is_err() {
            BUSY.store(false, Relaxed);
        }
    }
}

// ---- sums ----

struct Sum<'a> {
    t: &'a [char],
    i: usize,
    depth: u32,
}

impl Sum<'_> {
    fn next(&mut self, any: &str) -> Option<char> {
        let c = *self.t.get(self.i)?;
        any.contains(c).then(|| {
            self.i += 1;
            c
        })
    }
    fn add(&mut self) -> Option<f64> {
        let mut v = self.multiply()?;
        while let Some(c) = self.next("+-") {
            let from = self.i;
            let r = self.multiply()?;
            // "80 + 15%" adds a share of what is there.
            let share =
                self.t[self.i - 1] == '%' && self.t[from..self.i - 1].iter().all(|c| c.is_ascii_digit() || *c == '.');
            let r = if share { v * r } else { r };
            v = if c == '+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn multiply(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(c) = self.next("*x×/÷%") {
            // "20%" is a share; "7%3" a remainder.
            if c == '%' && self.t.get(self.i).is_none_or(|n| !n.is_ascii_digit() && *n != '(') {
                v /= 100.0;
                continue;
            }
            let r = self.power()?;
            v = match c {
                '/' | '÷' => v / r,
                '%' => v % r,
                _ => v * r,
            };
        }
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        if self.next("-").is_some() {
            return Some(-self.power()?);
        }
        let mut v = self.atom()?;
        if self.next("!").is_some() {
            v = (v == v.trunc() && (0.0..=170.0).contains(&v)).then(|| (1..=v as u32).map(f64::from).product())?;
        }
        Some(if self.next("^").is_some() { v.powf(self.power()?) } else { v })
    }
    fn atom(&mut self) -> Option<f64> {
        if self.next("(").is_some() {
            self.depth += 1;
            if self.depth > 50 {
                return None;
            }
            let v = self.add()?;
            self.next(")")?;
            return Some(v);
        }
        let from = self.i;
        while self.t.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() && *c != 'x') {
            self.i += 1;
        }
        let word: String = self.t[from..self.i].iter().collect();
        if !word.is_empty() {
            if word == "pi" {
                return Some(std::f64::consts::PI);
            }
            let f: fn(f64) -> f64 = match word.as_str() {
                "sqrt" => f64::sqrt,
                "cbrt" => f64::cbrt,
                "sin" => |v| v.to_radians().sin(),
                "cos" => |v| v.to_radians().cos(),
                "tan" => |v| v.to_radians().tan(),
                "ln" => f64::ln,
                "log" => f64::log10,
                "abs" => f64::abs,
                "round" => f64::round,
                _ => return None,
            };
            return (self.t.get(self.i) == Some(&'(')).then(|| self.atom()).flatten().map(f);
        }
        while self.t.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
            self.i += 1;
        }
        let at = |n: usize| self.t.get(self.i + n).copied().unwrap_or(' ');
        // "1e3", "1.5k"
        if at(0) == 'e' && at(1).is_ascii_digit() {
            self.i += 1;
            while self.t.get(self.i).is_some_and(char::is_ascii_digit) {
                self.i += 1;
            }
        }
        let v: f64 = self.t[from..self.i].iter().collect::<String>().parse().ok()?;
        let thousand = self.t.get(self.i) == Some(&'k') && !self.t.get(self.i + 1).is_some_and(|c| c.is_alphanumeric());
        self.i += thousand as usize;
        Some(if thousand { v * 1000.0 } else { v })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_sums() {
        for (q, a) in [
            ("1920*1080/2", "1036800"),
            ("2+3*4", "14"),
            ("(2+3)*4", "20"),
            ("2^3^2", "512"),
            ("-3+5", "2"),
            ("0.1+0.2", "0.3"),
            ("200*15%", "30"),
            ("17%5", "2"),
            ("1,000 x 3", "3000"),
            ("-2^2", "-4"),
            ("1,5*3", "4.5"),
            ("1,234,567 + 1", "1234568"),
            ("15% of 80", "12"),
            ("20% off 80", "64"),
            ("80 + 15%", "92"),
            ("80-10%", "72"),
            ("sqrt(16)", "4"),
            ("2*sqrt(9)+1", "7"),
            ("sin(90)", "1"),
            ("pi*2", "6.2831853072"),
            ("10 plus 5", "15"),
            ("20 minus 3", "17"),
            ("5 times 6", "30"),
            ("100 divided by 4", "25"),
            ("20 percent of 150", "30"),
            ("sqrt 144", "12"),
            ("square root of 16", "4"),
            ("5 squared", "25"),
            ("5!", "120"),
            ("17 mod 5", "2"),
            ("2**10", "1024"),
            ("1.5k * 2", "3000"),
            ("1e3*2", "2000"),
            ("0xff", "255"),
            ("255 in hex", "0xff"),
            ("0b1010", "10"),
            ("255 to binary", "0b11111111"),
            ("80 is what percent of 200", "40%"),
        ] {
            assert_eq!(solve(q).as_deref(), Some(a), "{q}");
        }
    }

    #[test]
    fn turns_units_into_others() {
        for (q, a) in [
            ("3 km in miles", "1.86411 mi"),
            ("3km to m", "3000 m"),
            ("180 cm in ft", "5.90551 ft"),
            ("72 f in c", "22.2222 °C"),
            ("20 c to f", "68 °F"),
            ("100 kg in lbs", "220.462 lb"),
            ("5 gb in mb", "5000 MB"),
            ("100 km/h in mph", "62.1371 mph"),
            ("90 min in hours", "1.5 h"),
            ("2 ha in m2", "20000 m2"),
            ("12 in in cm", "30.48 cm"),
            ("1+2 km in m", "3000 m"),
            ("5'11 in cm", "180.34 cm"),
            ("5'11\" to m", "1.8034 m"),
            ("5 ft 11 in in cm", "180.34 cm"),
            ("5 ft 11 in cm", "180.34 cm"),
            ("6ft in cm", "182.88 cm"),
            ("kg to lbs", "2.20462 lb"),
            ("12*3+", "36"),
            ("(12+3", "15"),
            ("2*(3+4", "14"),
            ("12*3+(", "36"),
            ("100 ft2 in m2", "9.2903 m2"),
            ("30 degrees celsius in fahrenheit", "86 °F"),
            ("2 months in days", "60.875 day"),
            ("100 mbps in mb/s", "12.5 MB/s"),
            ("12 mb/s in mbps", "96 Mbps"),
        ] {
            assert_eq!(solve(q).as_deref(), Some(a), "{q}");
        }
        RATES.set(Some([("USD", 1.0), ("EUR", 0.9), ("AUD", 1.5)].map(|(k, v)| (k.to_string(), v)).into()));
        for (q, a) in [
            ("100 usd in eur", "90.00 EUR"),
            ("$30 to euros", "18.00 EUR"),
            ("45 aud in usd", "30.00 USD"),
            ("usd to aud", "1.50 AUD"),
            ("euro in aud", "1.67 AUD"),
            ("100 usd", "150.00 AUD"),
            ("usd aud", "1.50 AUD"),
            ("100 usd aud", "150.00 AUD"),
            ("us dollars to aud", "1.50 AUD"),
            ("100 us dollars in aud", "150.00 AUD"),
            ("usd", "1.50 AUD"),
            ("100 aud", "66.67 USD"),
        ] {
            assert_eq!(solve(q).as_deref(), Some(a), "{q}");
        }
        assert_eq!(solve("0,125*8").as_deref(), Some("1"));
        assert_eq!(solve("12,500*2").as_deref(), Some("25000"));
        assert_eq!(solve("1,000,000/2").as_deref(), Some("500000"));
        assert_eq!(solve("1234,567*1").as_deref(), Some("1234.567"));
        // To the last figure, or marked as rounded.
        assert_eq!(solve("2^64").as_deref(), Some("18446744073709551616"));
        assert_eq!(solve("(2^64-1)/3 + 1").as_deref(), Some("6148914691236517206"));
        assert_eq!(solve("2^200").as_deref(), Some("≈ 1.606938044 × 10^60"));
        assert_eq!(solve("10 abc in def"), None);
    }

    #[test]
    fn leaves_other_text_alone() {
        for q in [
            "42",
            "factorio",
            "7-zip",
            "1/0",
            "2+",
            "(12",
            "-5",
            "3..1+2",
            "+",
            "",
            "3 km",
            "windows 11 in a box",
            "2 cats in 3 hats",
            "log 4 to file",
            "how to in windows",
            "log in to steam",
            "map to drive",
            "mail to mum",
            "pound",
            "cad",
            "cup",
            "hex",
            "4k",
            "4k video",
            "report 5k",
            "0x",
            "top 100",
            "100 sek chat",
            "5 km run",
            "!",
            "hi!",
        ] {
            assert_eq!(solve(q), None, "{q}");
        }
    }
}
