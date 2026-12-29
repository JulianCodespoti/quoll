//! Times and dates asked for in search: "time in tokyo", "5pm london in sydney", "days until christmas", "30 days from now".

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::System::Time::{SystemTimeToTzSpecificLocalTime, TIME_ZONE_INFORMATION};
use windows::core::{HSTRING, w};

const DAY: i64 = 86_400;
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Windows' name of a time zone, and the places and short names people use for it. Windows knows about daylight saving.
const ZONES: &[(&str, &str)] = &[
    ("AUS Eastern Standard Time", "sydney|melbourne|canberra|hobart|aest|aedt|aet|nsw|victoria"),
    ("E. Australia Standard Time", "brisbane|queensland|gold coast|cairns"),
    ("Cen. Australia Standard Time", "adelaide|acst|acdt"),
    ("AUS Central Standard Time", "darwin"),
    ("W. Australia Standard Time", "perth|awst"),
    ("New Zealand Standard Time", "auckland|wellington|christchurch|new zealand|nz|nzst|nzdt|nzt"),
    ("Fiji Standard Time", "fiji"),
    ("Tokyo Standard Time", "tokyo|osaka|kyoto|japan|jst"),
    ("Korea Standard Time", "seoul|korea|south korea|kst"),
    ("China Standard Time", "beijing|shanghai|shenzhen|china|hong kong|hk|hkt"),
    ("Taipei Standard Time", "taipei|taiwan"),
    ("Singapore Standard Time", "singapore|manila|philippines|kuala lumpur|malaysia|bali|sgt"),
    ("SE Asia Standard Time", "bangkok|thailand|hanoi|ho chi minh city|vietnam|jakarta|indonesia|ict"),
    ("India Standard Time", "delhi|new delhi|mumbai|bangalore|india|ist"),
    ("Sri Lanka Standard Time", "colombo|sri lanka"),
    ("Nepal Standard Time", "kathmandu|nepal"),
    ("Pakistan Standard Time", "karachi|pakistan"),
    ("Arabian Standard Time", "dubai|abu dhabi|uae"),
    ("Arab Standard Time", "riyadh|saudi arabia|qatar|doha"),
    ("Israel Standard Time", "tel aviv|jerusalem|israel"),
    ("Turkey Standard Time", "istanbul|turkey"),
    ("Iran Standard Time", "tehran|iran"),
    ("Russian Standard Time", "moscow|russia|msk"),
    ("FLE Standard Time", "kyiv|kiev|ukraine|helsinki|finland|eet|eest"),
    ("GTB Standard Time", "athens|greece|bucharest|romania"),
    ("Egypt Standard Time", "cairo|egypt"),
    ("South Africa Standard Time", "johannesburg|cape town|south africa"),
    ("W. Central Africa Standard Time", "lagos|nigeria"),
    ("E. Africa Standard Time", "nairobi|kenya"),
    (
        "W. Europe Standard Time",
        "berlin|munich|hamburg|frankfurt|germany|amsterdam|netherlands|rome|milan|italy|vienna|austria|zurich|switzerland|stockholm|sweden|oslo|norway|cet|cest",
    ),
    ("Romance Standard Time", "paris|france|madrid|barcelona|spain|brussels|belgium|copenhagen|denmark"),
    ("Central European Standard Time", "warsaw|poland"),
    ("Central Europe Standard Time", "prague|budapest|hungary|czechia"),
    (
        "GMT Standard Time",
        "london|england|uk|united kingdom|britain|scotland|edinburgh|manchester|dublin|ireland|lisbon|portugal|bst",
    ),
    ("UTC", "utc|gmt|zulu"),
    ("Greenwich Standard Time", "reykjavik|iceland"),
    (
        "Eastern Standard Time",
        "new york|nyc|new york city|boston|washington|miami|atlanta|detroit|philadelphia|toronto|montreal|ottawa|est|edt|et|eastern",
    ),
    ("Central Standard Time", "chicago|dallas|houston|austin|texas|winnipeg|cst|cdt|ct"),
    ("Mountain Standard Time", "denver|calgary|salt lake city|mst|mdt|mt"),
    ("US Mountain Standard Time", "phoenix|arizona"),
    (
        "Pacific Standard Time",
        "los angeles|la|san francisco|sf|seattle|san diego|las vegas|portland|california|vancouver|pst|pdt|pt|pacific",
    ),
    ("Alaskan Standard Time", "anchorage|alaska"),
    ("Hawaiian Standard Time", "honolulu|hawaii"),
    ("Central Standard Time (Mexico)", "mexico city|mexico"),
    ("E. South America Standard Time", "sao paulo|rio de janeiro|rio|brazil"),
    ("Argentina Standard Time", "buenos aires|argentina"),
    ("SA Pacific Standard Time", "bogota|colombia|lima|peru"),
    ("Pacific SA Standard Time", "santiago|chile"),
];

/// The answer to a question about a time or a date, or `None`. `text` is in lower case.
pub fn tell(text: &str) -> Option<String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    answer(text, now, &offset)
}

/// The time of day at a moment, with the day when that is not today.
pub fn wall(utc: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let (then, here) = (utc + offset(None, utc).unwrap_or(0), now + offset(None, now).unwrap_or(0));
    let (day, today) = (then.div_euclid(DAY), here.div_euclid(DAY));
    match day - today {
        0 => clock(then),
        1 => format!("{} tomorrow", clock(then)),
        2..=6 => format!("{} on {}", clock(then), DAYS[weekday(day)]),
        _ => format!("{} on {}", clock(then), long(day)),
    }
}

/// How many seconds a timer or reminder has to wait, and what it is for: "timer 10 minutes", "remind me at 5pm to call mum".
pub fn timer(text: &str) -> Option<(u64, String)> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    wait(text, now + offset(None, now)?)
}

fn wait(text: &str, here: i64) -> Option<(u64, String)> {
    let q = text.trim();
    let q = ["please ", "set a ", "set an ", "set ", "start a ", "start ", "new "]
        .iter()
        .fold(q, |q, p| q.strip_prefix(p).unwrap_or(q));
    if let Some(r) = q.strip_prefix("remind me ").or(q.strip_prefix("reminder ")) {
        return remind(r.split_whitespace().collect(), here);
    }
    let rest = ["timer for ", "timer in ", "timer ", "alarm for ", "alarm at ", "alarm in ", "alarm "]
        .iter()
        .find_map(|p| q.strip_prefix(p))
        .or(q.strip_suffix(" timer"))
        .or(q.strip_suffix(" alarm"))?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let words = &words[..];
    if let Some((m, ..)) = hour(words).filter(|h| h.2 == words.len() && (!h.1 || q.contains("alarm"))) {
        let span = (m * 60 - here.rem_euclid(DAY)).rem_euclid(DAY).max(1);
        return Some((span as u64, format!("Timer for {}", clock(m * 60))));
    }
    // "timer 10" is minutes, and so is "timer 1:30", with its seconds.
    let bare = || match words[..] {
        [w] => match w.split_once(':') {
            Some((m, s)) if s.len() == 2 => Some((m.parse::<i64>().ok()? * 60 + s.parse::<i64>().ok()?, 1)),
            _ => Some((w.parse::<i64>().ok()? * 60, 1)),
        },
        _ => None,
    };
    let (span, used) = lasting(words).or_else(bare)?;
    if !(1..=7 * DAY).contains(&span) {
        return None;
    }
    // "timer 10 minutes pizza"
    let name = words[used..].join(" ");
    let name = name.trim_start_matches("for ").trim_start_matches("the ").trim_start_matches("called ");
    if name.is_empty() {
        return Some((span as u64, format!("Timer for {}", spell(span))));
    }
    let mut c = name.chars();
    (name.len() > 2 && !q.ends_with(" timer")).then_some(())?;
    Some((span as u64, c.next()?.to_uppercase().chain(c).collect()))
}

/// "in 10 minutes to call mum", "to call mum tomorrow at 9am", "on monday at 5 to feed the cat". What it cannot place it leaves alone:
/// one that comes at the wrong time is worse than none.
fn remind(mut words: Vec<&str>, here: i64) -> Option<(u64, String)> {
    if words.iter().any(|w| ["every", "daily", "weekly", "when", "if"].contains(w)) {
        return None;
    }
    let today = here.div_euclid(DAY);
    let (mut day, mut night, mut time, mut span) = (None, false, None, None);
    let mut i = 0;
    while i < words.len() {
        let next = words.get(i + 1).copied().unwrap_or("");
        let weekday = |w: &str| DAYS.iter().any(|d| d.eq_ignore_ascii_case(w));
        let took = match words[i] {
            "today" if day.is_none() => {
                day = Some(today);
                1
            }
            "tomorrow" if day.is_none() => {
                day = Some(today + 1);
                1
            }
            "tonight" if day.is_none() => {
                (day, night) = (Some(today), true);
                1
            }
            "on" | "next" | "this" if day.is_none() && weekday(next) => {
                day = on(next, today, 0);
                2
            }
            w if day.is_none() && weekday(w) && (i == 0 || next == "at" || i + 1 == words.len()) => {
                day = on(w, today, 0);
                1
            }
            "on" if day.is_none() => match [5, 4, 3, 2]
                .into_iter()
                .find_map(|n| on(&words.get(i + 1..i + 1 + n - 1)?.join(" "), today, civil(today).0).map(|d| (d, n)))
            {
                Some((d, n)) => {
                    day =
                        if d < today { on(&words[i + 1..i + n].join(" "), today, civil(today).0 + 1) } else { Some(d) };
                    n
                }
                None => 0,
            },
            "in" if span.is_none() => match lasting(&words[i + 1..]) {
                Some((s, n)) => {
                    span = Some(s);
                    n + 1
                }
                None => 0,
            },
            "at" if time.is_none() => match hour(&words[i + 1..]) {
                Some((m, vague, n)) => {
                    time = Some((m, vague));
                    n + 1
                }
                None => 0,
            },
            // "tomorrow 9am"
            _ if time.is_none() => match hour(&words[i..]).filter(|h| !h.1) {
                Some((m, vague, n)) => {
                    time = Some((m, vague));
                    n
                }
                None => 0,
            },
            _ => 0,
        };
        if took == 0 { i += 1 } else { drop(words.drain(i..i + took)) }
    }
    let now = here.rem_euclid(DAY);
    // "in 2 days at 5pm"
    if let Some(s) = span.filter(|s| s % DAY == 0 && time.is_some() && day.is_none()) {
        (day, span) = (Some(today + s / DAY), None);
    }
    let span = match (span, day, time) {
        (Some(s), None, None) => s,
        (None, None, Some((m, vague))) => {
            if vague {
                (m * 60 - now).rem_euclid(DAY / 2)
            } else {
                (m * 60 - now).rem_euclid(DAY)
            }
        }
        (None, Some(d), time) => {
            let m = match time {
                Some((m, true)) if night => m % 720 + 720,
                // On another day, 1 to 6 are in the afternoon.
                Some((m, true)) if d > today => {
                    if m < 420 {
                        m + 720
                    } else {
                        m
                    }
                }
                Some((m, true)) => {
                    if m * 60 > now {
                        m
                    } else {
                        m % 720 + 720
                    }
                }
                Some((m, _)) => m,
                None if night => 1200,
                None if d > today => 540,
                None => return None,
            };
            let at = (d - today) * DAY + m * 60 - now;
            // Said on a Saturday, "on saturday at 5pm" may be today.
            if at > 7 * DAY && at - 7 * DAY < DAY - now && d == today + 7 { at - 7 * DAY } else { at }
        }
        _ => return None,
    };
    if !(1..=400 * DAY).contains(&span) {
        return None;
    }
    let left = words.join(" ");
    if ["next week", "next month", "in the morning", "this evening", "this afternoon", "weekend"]
        .iter()
        .any(|w| left.contains(w))
    {
        return None;
    }
    let what = ["to ", "for ", "that ", "about "].iter().find_map(|p| left.strip_prefix(p)).unwrap_or(&left).trim();
    if what.is_empty() {
        return Some((
            span as u64,
            if span < DAY && day.is_none() && time.is_none() {
                format!("Timer for {}", spell(span))
            } else {
                "Your reminder".into()
            },
        ));
    }
    let mut c = what.chars();
    Some((span as u64, c.next()?.to_uppercase().chain(c).collect()))
}

/// A time of the day at the beginning, in minutes; whether it leaves open which half of the day is meant; and how many words it took.
fn hour(words: &[&str]) -> Option<(i64, bool, usize)> {
    let first = *words.first()?;
    if let Some(m) = words.get(1).filter(|h| matches!(**h, "am" | "pm")).and_then(|h| time(&format!("{first}{h}"))) {
        return Some((m, false, 2));
    }
    let h: Option<i64> = first.split(':').next()?.parse().ok();
    let vague = h.is_some_and(|h| (1..=12).contains(&h)) && !first.starts_with('0');
    let m = time(first).or_else(|| Some(h.filter(|_| vague && !first.contains(':'))? * 60))?;
    Some((m, vague, 1))
}

/// How long something lasts, in seconds, and how many words it took: "10 minutes", "1 hour and 30 min", "90s", "half an hour", "2 days".
fn lasting(words: &[&str]) -> Option<(i64, usize)> {
    let (mut used, mut span) = (0, 0.0);
    while let Some(w) = words.get(used) {
        // "1h30m"
        if let Some(n) = strung(w) {
            (span, used) = (span + n, used + 1);
            continue;
        }
        let digits = w.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(w.len());
        let (n, unit) = w.split_at(digits);
        let n: f64 = match n {
            "" => match *w {
                "a" | "an" | "one" => 1.0,
                "two" => 2.0,
                "half" => 0.5,
                "and"
                    if used > 0 && words.get(used + 1).is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit())) =>
                {
                    used += 1;
                    continue;
                }
                _ => break,
            },
            n => match n.parse() {
                Ok(n) => n,
                _ => break,
            },
        };
        let (unit, took) = match (unit.is_empty() || digits == 0, words.get(used + 1).copied().unwrap_or("")) {
            (false, _) => (unit, 1),
            (true, "a" | "an") => (words.get(used + 2).copied().unwrap_or(""), 3),
            (true, u) => (u, 2),
        };
        span += n * match unit {
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "day" | "days" => 86_400.0,
            "week" | "weeks" => 604_800.0,
            _ => break,
        };
        used += took;
    }
    (used > 0 && span > 0.0).then_some((span as i64, used))
}

/// Several at once without a space: "1h30m", "2h15", "1m30s".
fn strung(w: &str) -> Option<f64> {
    let (h, rest) = w.split_once('h').map_or((0.0, w), |(h, r)| (h.parse().unwrap_or(-1.0), r));
    let (m, rest) = rest.split_once('m').map_or((0.0, rest), |(m, r)| (m.parse().unwrap_or(-1.0), r));
    let more = rest.trim_end_matches('s');
    let last: f64 = if more.is_empty() { 0.0 } else { more.parse().ok()? };
    let last = if w.contains('m') { last } else { last * 60.0 };
    let several = [w.contains('h'), w.contains('m'), !more.is_empty()].iter().filter(|x| **x).count() > 1;
    (several && h >= 0.0 && m >= 0.0).then_some(h * 3600.0 + m * 60.0 + last)
}

fn spell(span: i64) -> String {
    let part = |n: i64, w: &str| (n > 0).then(|| format!("{n} {w}{}", if n == 1 { "" } else { "s" }));
    [part(span / DAY, "day"), part(span / 3600 % 24, "hour"), part(span / 60 % 60, "minute"), part(span % 60, "second")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

type Offset<'a> = &'a dyn Fn(Option<&str>, i64) -> Option<i64>;

fn answer(text: &str, now: i64, offset: Offset) -> Option<String> {
    let q = text.trim().trim_end_matches('?').trim().replace('\u{2019}', "'");
    let q = &q[..];
    if q.len() < 4 || q.len() > 80 {
        return None;
    }
    let here = now + offset(None, now)?;
    let today = here.div_euclid(DAY);
    if ["time now", "what time is it", "whats the time", "what's the time", "what is the time", "current time"]
        .contains(&q)
    {
        return Some(format!("{}, {}", clock(here), DAYS[weekday(today)]));
    }
    if [
        "what day is it",
        "what day is today",
        "what day is it today",
        "what date is it",
        "what's the date",
        "whats the date",
        "what is the date",
        "today's date",
        "todays date",
        "date today",
        "what is today's date",
    ]
    .contains(&q)
    {
        return Some(long(today));
    }
    if ["what week is it", "week number", "current week", "what week is this", "week of the year"].contains(&q) {
        return Some(format!("Week {}", week(today)));
    }
    // "time in tokyo", "tokyo time"
    let place = [
        "what time is it in ",
        "what's the time in ",
        "whats the time in ",
        "what is the time in ",
        "current time in ",
        "time now in ",
        "time in ",
        "time at ",
        "time ",
    ]
    .iter()
    .find_map(|p| q.strip_prefix(p));
    if let Some(z) = place.or(q.strip_suffix(" time now")).or(q.strip_suffix(" time")).and_then(zone) {
        let there = now + offset(Some(z), now)?;
        return Some(format!("{}, {}", clock(there), DAYS[weekday(there.div_euclid(DAY))]));
    }
    meeting(q, now, offset).or_else(|| until(q, today)).or_else(|| away(q, today)).or_else(|| named(q, today))
}

/// "5pm london in sydney", "3pm est"
fn meeting(q: &str, now: i64, offset: Offset) -> Option<String> {
    let (left, to) = [" in ", " to "].iter().find_map(|w| q.split_once(w)).unwrap_or((q, ""));
    let mut words = left.split(' ');
    let first = words.next()?;
    let mut rest: Vec<&str> = words.collect();
    let minutes = match rest.first().copied() {
        Some(half @ ("am" | "pm")) => {
            let m = time(&format!("{first}{half}"))?;
            rest.remove(0);
            m
        }
        _ => time(first)?,
    };
    let from = match rest.join(" ") {
        w if w.is_empty() => None,
        w => Some(zone(&w)?),
    };
    let to = if to.is_empty() { None } else { Some(zone(to)?) };
    if from == to {
        return None;
    }
    let day = (now + offset(from, now)?).div_euclid(DAY);
    let meant = day * DAY + minutes * 60;
    // Whether daylight saving is on depends on the moment that is looked for, so this is done twice.
    let mut utc = meant - offset(from, now)?;
    utc = meant - offset(from, utc)?;
    let there = utc + offset(to, utc)?;
    Some(
        clock(there)
            + match there.div_euclid(DAY) - day {
                0 => "",
                1 => " the next day",
                _ => " the day before",
            },
    )
}

/// "days until christmas", "how many days since 1 march"
fn until(q: &str, today: i64) -> Option<String> {
    let (left, date, back) = [" until ", " till ", " til ", " to ", " before "]
        .iter()
        .find_map(|w| q.split_once(w))
        .map(|(l, d)| (l, d, false))
        .or_else(|| q.split_once(" since ").map(|(l, d)| (l, d, true)))?;
    let weeks = left.ends_with("weeks");
    if !["days", "how many days", "how long", "sleeps", "weeks", "how many weeks", "number of days", "countdown"]
        .contains(&left)
    {
        return None;
    }
    let (y, ..) = civil(today);
    let day = if back {
        on(date, today, y).filter(|d| *d <= today).or_else(|| on(date, today, y - 1))
    } else {
        on(date, today, y).filter(|d| *d >= today).or_else(|| on(date, today, y + 1))
    }?;
    let n = (day - today).abs();
    Some(if weeks {
        let (w, d) = (n / 7, n % 7);
        format!(
            "{w} week{}{}",
            if w == 1 { "" } else { "s" },
            match d {
                0 => String::new(),
                1 => " and 1 day".into(),
                d => format!(" and {d} days"),
            }
        )
    } else {
        format!("{n} day{}", if n == 1 { "" } else { "s" })
    })
}

/// "30 days from now", "2 weeks ago", "in 3 months", "today + 90 days", "6 weeks after 1 march"
fn away(q: &str, today: i64) -> Option<String> {
    let q = ["what is the date ", "what date is ", "what day is ", "date "]
        .iter()
        .find_map(|p| q.strip_prefix(p))
        .unwrap_or(q);
    let (span, from, sign) = if let Some(s) = q.strip_prefix("in ") {
        (s, today, 1)
    } else if let Some(s) = q.strip_suffix(" ago") {
        (s, today, -1)
    } else if let Some((a, b)) = [" + ", " plus "].iter().find_map(|w| q.split_once(w)).filter(|p| p.0 == "today") {
        (b, on(a, today, 0)?, 1)
    } else if let Some((_, b)) = [" - ", " minus "].iter().find_map(|w| q.split_once(w)).filter(|p| p.0 == "today") {
        (b, today, -1)
    } else {
        let (s, d, sign) = [(" from ", 1), (" after ", 1), (" before ", -1)]
            .iter()
            .find_map(|(w, s)| q.split_once(w).map(|(a, b)| (a, b, *s)))?;
        (s, if d == "now" { today } else { on(d, today, civil(today).0)? }, sign)
    };
    let (n, unit) = span.trim().split_once(' ')?;
    let n: i64 = match n {
        "a" | "one" => 1,
        "two" => 2,
        "three" => 3,
        n => n.parse().ok().filter(|n| (0..=100_000).contains(n))?,
    };
    let day = match unit {
        "day" | "days" => from + sign * n,
        "week" | "weeks" => from + sign * n * 7,
        "fortnight" | "fortnights" => from + sign * n * 14,
        "month" | "months" | "year" | "years" => {
            let (y, m, d) = civil(from);
            let all = y * 12 + m as i64 - 1 + sign * n * if unit.starts_with('y') { 12 } else { 1 };
            let (y, m) = (all.div_euclid(12), all.rem_euclid(12) as u32 + 1);
            days(y, m, d.min(length(y, m)))
        }
        _ => return None,
    };
    Some(long(day))
}

/// "when is easter", "christmas 2027"
fn named(q: &str, today: i64) -> Option<String> {
    let asked = ["when is ", "what day is ", "what date is ", "what day was ", "when was "]
        .iter()
        .find_map(|p| q.strip_prefix(p));
    let year = q.rsplit(' ').next().is_some_and(|w| w.len() == 4 && w.parse::<u32>().is_ok());
    // A date with its year may be the name of a file, a holiday with its year hardly.
    if asked.is_none()
        && !(year && q.starts_with(|c: char| c.is_alphabetic()) && holiday(q.rsplit_once(' ')?.0, 2000).is_some())
    {
        return None;
    }
    let date = asked.unwrap_or(q);
    let (y, ..) = civil(today);
    let day = on(date, today, y)?;
    Some(long(if day < today && !q.contains(" was ") { on(date, today, y + 1)? } else { day }))
}

/// The day somebody means, counted from 1970. `y` is the year where none is given.
fn on(text: &str, today: i64, y: i64) -> Option<i64> {
    let t = text.trim().trim_start_matches("the ").replace(',', "");
    match &t[..] {
        "today" | "now" => return Some(today),
        "tomorrow" => return Some(today + 1),
        "yesterday" => return Some(today - 1),
        _ => {}
    }
    let day = t.trim_start_matches("next ");
    if let Some(i) = DAYS.iter().position(|d| d.to_lowercase() == day) {
        return Some(today + (i as i64 - weekday(today) as i64 - 1).rem_euclid(7) + 1);
    }
    let number = |s: &str| s.parse::<i64>().ok();
    // 2027-03-01, and 1/3/2027 with the day first
    let p: Vec<&str> = t.split(['-', '/', '.']).collect();
    if let [a, b, c] = p[..] {
        let (y, m, d) = if a.len() == 4 {
            (number(a)?, number(b)?, number(c)?)
        } else {
            (number(c).filter(|_| c.len() == 4)?, number(b)?, number(a)?)
        };
        return real(y, m, d);
    }
    if let [a, b] = p[..] {
        return real(y, number(b)?, number(a)?);
    }
    let mut w: Vec<&str> = t.split_whitespace().filter(|w| *w != "of").collect();
    let year = w.last().filter(|w| w.len() == 4).and_then(|w| number(w)).filter(|y| (1800..2300).contains(y));
    if year.is_some() {
        w.pop();
    }
    let y = year.unwrap_or(y);
    if let Some(d) = holiday(&w.join(" "), y) {
        return Some(d);
    }
    let [a, b] = w[..] else { return None };
    let month =
        |s: &str| MONTHS.iter().position(|m| s.len() > 2 && m.to_lowercase().starts_with(s)).map(|i| i as i64 + 1);
    let nth = |s: &str| number(["st", "nd", "rd", "th"].iter().find_map(|e| s.strip_suffix(e)).unwrap_or(s));
    match (nth(a), month(b), month(a), nth(b)) {
        (Some(d), Some(m), ..) | (.., Some(m), Some(d)) => real(y, m, d),
        _ => None,
    }
}

fn holiday(name: &str, y: i64) -> Option<i64> {
    // The nth weekday of a month.
    let nth = |m: u32, day: usize, n: i64| {
        let first = days(y, m, 1);
        first + (day as i64 - weekday(first) as i64).rem_euclid(7) + 7 * (n - 1)
    };
    Some(match name.replace('\'', "").trim_end_matches(" day") {
        "christmas" | "xmas" => days(y, 12, 25),
        "christmas eve" | "xmas eve" => days(y, 12, 24),
        "boxing" => days(y, 12, 26),
        "new year" | "new years" => days(y, 1, 1),
        "new years eve" | "new year eve" | "nye" => days(y, 12, 31),
        "australia" => days(y, 1, 26),
        "valentines" => days(y, 2, 14),
        "anzac" => days(y, 4, 25),
        "halloween" => days(y, 10, 31),
        "mothers" => nth(5, 6, 2),
        "fathers" => nth(9, 6, 1),
        "easter" | "easter sunday" => easter(y),
        "good friday" => easter(y) - 2,
        "easter monday" => easter(y) + 1,
        _ => return None,
    })
}

fn easter(y: i64) -> i64 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let n = h + l - 7 * ((a + 11 * h + 22 * l) / 451) + 114;
    days(y, (n / 31) as u32, (n % 31 + 1) as u32)
}

fn zone(name: &str) -> Option<&'static str> {
    let name = name.trim().trim_start_matches("the ");
    ZONES.iter().find(|z| z.1.split('|').any(|n| n == name)).map(|z| z.0)
}

/// Minutes since midnight: "5pm", "5:30pm", "17:00", "noon".
fn time(s: &str) -> Option<i64> {
    match s {
        "noon" | "midday" => return Some(720),
        "midnight" => return Some(0),
        _ => {}
    }
    let (t, half) = s.strip_suffix("pm").map(|t| (t, 2)).or(s.strip_suffix("am").map(|t| (t, 1))).unwrap_or((s, 0));
    let (h, m) = t.split_once([':', '.']).map_or((t, None), |(h, m)| (h, Some(m)));
    if half == 0 && !s.contains(':') || m.is_some_and(|m| m.len() != 2) {
        return None;
    }
    let (h, m): (i64, i64) = (h.parse().ok()?, m.map_or(Some(0), |m| m.parse().ok())?);
    let h = match half {
        0 => h,
        _ if !(1..=12).contains(&h) => return None,
        1 => h % 12,
        _ => h % 12 + 12,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

// ---- the calendar ----

fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((m as i64 + 9) % 12) + 2) / 5 + d as i64 - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn civil(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let y = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * y + y / 4 - y / 100);
    let mp = (5 * of_year + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + era * 400 + (m <= 2) as i64, m, (of_year - (153 * mp + 2) / 5 + 1) as u32)
}

fn length(y: i64, m: u32) -> u32 {
    (days(if m == 12 { y + 1 } else { y }, m % 12 + 1, 1) - days(y, m, 1)) as u32
}

fn real(y: i64, m: i64, d: i64) -> Option<i64> {
    ((1..=12).contains(&m) && d >= 1 && d <= length(y, m as u32) as i64).then(|| days(y, m as u32, d as u32))
}

fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// The week a day is in, as calendars number them: the first is the one with the first Thursday.
fn week(day: i64) -> i64 {
    let thursday = day - weekday(day) as i64 + 3;
    (thursday - days(civil(thursday).0, 1, 1)) / 7 + 1
}

fn clock(t: i64) -> String {
    let m = t.rem_euclid(DAY) / 60;
    format!("{}:{:02}", m / 60, m % 60)
}

fn long(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{} {d} {} {y}", DAYS[weekday(day)], MONTHS[m as usize - 1])
}

/// How far a zone is ahead of UTC at a moment, in seconds; without a name, the one this PC is in.
fn offset(zone: Option<&str>, utc: i64) -> Option<i64> {
    let info = zone.map(|z| {
        // What the registry holds: three differences and when each half of the year begins.
        let mut raw = [0u8; 44];
        let mut size = raw.len() as u32;
        let key = HSTRING::from(format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{z}"));
        let done = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &key,
                w!("TZI"),
                RRF_RT_REG_BINARY,
                None,
                Some(raw.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        let long = |i: usize| i32::from_le_bytes(raw[i..i + 4].try_into().unwrap());
        let date = |i: usize| {
            let s = |n: usize| u16::from_le_bytes(raw[i + 2 * n..i + 2 * n + 2].try_into().unwrap());
            SYSTEMTIME {
                wYear: s(0),
                wMonth: s(1),
                wDayOfWeek: s(2),
                wDay: s(3),
                wHour: s(4),
                wMinute: s(5),
                wSecond: s(6),
                wMilliseconds: s(7),
            }
        };
        (done.is_ok() && size == 44).then(|| TIME_ZONE_INFORMATION {
            Bias: long(0),
            StandardBias: long(4),
            DaylightBias: long(8),
            StandardDate: date(12),
            DaylightDate: date(28),
            ..Default::default()
        })
    });
    let info = match info {
        Some(None) => return None,
        Some(i) => i,
        None => None,
    };
    let (y, m, d) = civil(utc.div_euclid(DAY));
    let s = utc.rem_euclid(DAY);
    let st = SYSTEMTIME {
        wYear: y as u16,
        wMonth: m as u16,
        wDay: d as u16,
        wHour: (s / 3600) as u16,
        wMinute: (s / 60 % 60) as u16,
        wSecond: (s % 60) as u16,
        ..Default::default()
    };
    let mut out = SYSTEMTIME::default();
    unsafe { SystemTimeToTzSpecificLocalTime(info.as_ref().map(|i| i as *const _), &st, &mut out) }.ok()?;
    Some(
        days(out.wYear as i64, out.wMonth as u32, out.wDay as u32) * DAY
            + out.wHour as i64 * 3600
            + out.wMinute as i64 * 60
            + out.wSecond as i64
            - utc,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_about_times_and_dates() {
        // Saturday 26 December 2026, 13:05 in Sydney.
        let now = days(2026, 12, 26) * DAY + 2 * 3600 + 5 * 60;
        let ask = |q: &str| answer(q, now, &|z, t| offset(z.or(Some("AUS Eastern Standard Time")), t));
        for (q, a) in [
            ("time in tokyo", "11:05, Saturday"),
            ("what time is it in london?", "2:05, Saturday"),
            ("new york time", "21:05, Friday"),
            ("time in la", "18:05, Friday"),
            ("utc time", "2:05, Saturday"),
            ("time now", "13:05, Saturday"),
            ("5pm london in sydney", "4:00 the next day"),
            ("3pm est to aest", "7:00 the next day"),
            ("9:30 am in tokyo", "7:30"),
            ("17:00 berlin", "3:00 the next day"),
            ("noon in new york", "20:00 the day before"),
            ("days until christmas", "364 days"),
            ("days until new year", "6 days"),
            ("how many days until 1 jan", "6 days"),
            ("days till christmas", "364 days"),
            ("days until 2027-03-01", "65 days"),
            ("days since 2026-01-01", "359 days"),
            ("days until friday", "6 days"),
            ("weeks until easter", "13 weeks and 1 day"),
            ("days since 1 march", "300 days"),
            ("days until tomorrow", "1 day"),
            ("30 days from now", "Monday 25 January 2027"),
            ("today + 30 days", "Monday 25 January 2027"),
            ("2 weeks from today", "Saturday 9 January 2027"),
            ("date in 2 weeks", "Saturday 9 January 2027"),
            ("3 months ago", "Saturday 26 September 2026"),
            ("in 2 months", "Friday 26 February 2027"),
            ("1 year from now", "Sunday 26 December 2027"),
            ("what week is it", "Week 52"),
            ("what day is it", "Saturday 26 December 2026"),
            ("christmas 2027", "Saturday 25 December 2027"),
            ("christmas day 2027", "Saturday 25 December 2027"),
            ("when is easter", "Sunday 28 March 2027"),
            ("what day is 1 jan 2027", "Friday 1 January 2027"),
            ("when is mother's day", "Sunday 9 May 2027"),
        ] {
            assert_eq!(ask(q).as_deref(), Some(a), "{q}");
        }
        for q in [
            "time machine",
            "time to cook",
            "summer time",
            "in 2 cats",
            "days gone",
            "days to come",
            "report 2026",
            "10:30 to 12:00",
            "up to date",
            "sleeps",
            "5 to 7",
            "way to go",
            "what day",
            "2 weeks notice",
            "back to work",
            "ok",
            "steam in home",
        ] {
            assert_eq!(ask(q), None, "{q}");
        }
        // Saturday, 13:00.
        let here = days(2026, 12, 26) * DAY + 13 * 3600;
        let (h, d) = (3600, 86_400);
        for (q, n, w) in [
            ("timer 10 minutes", 600, "Timer for 10 minutes"),
            ("10 min timer", 600, "Timer for 10 minutes"),
            ("set timer 5 min", 300, "Timer for 5 minutes"),
            ("set a timer for 1 hour 30 min", 5400, "Timer for 1 hour 30 minutes"),
            ("timer 90s", 90, "Timer for 1 minute 30 seconds"),
            ("timer 10", 600, "Timer for 10 minutes"),
            ("timer half an hour", 1800, "Timer for 30 minutes"),
            ("alarm 7am", 18 * h, "Timer for 7:00"),
            ("alarm at 14:30", 5400, "Timer for 14:30"),
            ("alarm 7", 18 * h, "Timer for 7:00"),
            ("timer 1:30", 90, "Timer for 1 minute 30 seconds"),
            ("timer 1h30m", 5400, "Timer for 1 hour 30 minutes"),
            ("timer 2h15", 8100, "Timer for 2 hours 15 minutes"),
            ("timer 1m30s", 90, "Timer for 1 minute 30 seconds"),
            ("timer 10 minutes pizza", 600, "Pizza"),
            ("timer 10 min for the eggs", 600, "Eggs"),
            ("remind me in 1h30m to eat", 5400, "Eat"),
            ("remind me at 1:30 lunch", 1800, "Lunch"),
            ("remind me at 8 to eat", 7 * h, "Eat"),
            ("remind me in 10 minutes to call mum", 600, "Call mum"),
            ("remind me to call mum in 10 minutes", 600, "Call mum"),
            ("remind me at 5pm to feed the cat", 4 * h, "Feed the cat"),
            ("remind me in an hour", h, "Timer for 1 hour"),
            ("remind me about the oven in 1 hour and 5 minutes", 3900, "The oven"),
            ("remind me at 5 to call mum", 4 * h, "Call mum"),
            ("remind me at 9 to call mum", 8 * h, "Call mum"),
            ("remind me at 9am to call mum", 20 * h, "Call mum"),
            ("remind me at 5:30 to go", 4 * h + 1800, "Go"),
            ("remind me at 17:30 to go", 4 * h + 1800, "Go"),
            ("remind me tomorrow to call mum", 20 * h, "Call mum"),
            ("remind me tomorrow at 9am to call mum", 20 * h, "Call mum"),
            ("remind me to call mum tomorrow at 5", 28 * h, "Call mum"),
            ("remind me tomorrow 8am to run", 19 * h, "Run"),
            ("remind me tonight to lock up", 7 * h, "Lock up"),
            ("remind me tonight at 11 to lock up", 10 * h, "Lock up"),
            ("remind me today at 6 to cook", 5 * h, "Cook"),
            ("remind me on monday at 10am to call the bank", 45 * h, "Call the bank"),
            ("remind me monday to call the bank", 44 * h, "Call the bank"),
            ("remind me to call the bank on monday", 44 * h, "Call the bank"),
            ("remind me on saturday at 5pm to eat", 4 * h, "Eat"),
            ("remind me on saturday to eat", 7 * d - 4 * h, "Eat"),
            ("remind me in 2 days to pay rent", 2 * d, "Pay rent"),
            ("remind me in 2 days at 5pm to pay rent", 2 * d + 4 * h, "Pay rent"),
            ("remind me on 5 jan to pay rent", 10 * d - 4 * h, "Pay rent"),
            ("remind me on the 5th of january at 10am to pay rent", 10 * d - 3 * h, "Pay rent"),
            ("remind me tomorrow", 20 * h, "Your reminder"),
        ] {
            assert_eq!(wait(q, here), Some((n, w.to_string())), "{q}");
        }
        for q in [
            "timer",
            "timer resolution",
            "remind me",
            "remind me in the morning",
            "timer 10 cats",
            "react 18 timer",
            "remind me why rust",
            "set",
            "timer 0",
            "alarm",
            "remind me every monday at 9am to work",
            "remind me next week at 9am to work",
            "remind me today at 9am to wake up",
            "remind me today to work",
            "remind me to work",
        ] {
            assert_eq!(wait(q, here), None, "{q}");
        }
        assert_eq!(
            (civil(days(2000, 2, 29)), length(2100, 2), week(days(2027, 1, 1)), week(days(2024, 12, 30))),
            ((2000, 2, 29), 28, 53, 1)
        );
    }
}
