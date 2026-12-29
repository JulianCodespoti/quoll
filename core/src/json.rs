//! A small JSON reader for `http`, `command` and `file` sources.

use crate::hub::Value;

pub fn parse(text: &str) -> Option<Value> {
    let t = text.trim_start_matches('\u{feff}').trim();
    // Plain text is common here; do not mistake a lone number or word for a document.
    if !t.starts_with(['{', '[']) {
        return None;
    }
    let mut p = Parser { b: t.as_bytes(), i: 0 };
    let v = p.value(0)?;
    p.space();
    (p.i == p.b.len()).then_some(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.b.get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }
    fn word(&mut self, w: &str, v: Value) -> Option<Value> {
        self.b[self.i..].starts_with(w.as_bytes()).then(|| {
            self.i += w.len();
            v
        })
    }
    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 64 {
            return None;
        }
        self.space();
        match *self.b.get(self.i)? {
            b'{' => {
                self.i += 1;
                let mut out = Vec::new();
                if self.eat(b'}') {
                    return Some(Value::Map(out));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return None;
                    }
                    out.push((k, self.value(depth + 1)?));
                    if self.eat(b'}') {
                        return Some(Value::Map(out));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut out = Vec::new();
                if self.eat(b']') {
                    return Some(Value::List(out));
                }
                loop {
                    out.push(self.value(depth + 1)?);
                    if self.eat(b']') {
                        return Some(Value::List(out));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'"' => self.string().map(Value::Text),
            b't' => self.word("true", Value::Bool(true)),
            b'f' => self.word("false", Value::Bool(false)),
            b'n' => self.word("null", Value::Nil),
            _ => {
                let from = self.i;
                while self.b.get(self.i).is_some_and(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[from..self.i]).ok()?.parse().ok().map(Value::Num)
            }
        }
    }
    fn hex(&mut self) -> Option<u32> {
        let v = u32::from_str_radix(std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?, 16).ok()?;
        self.i += 4;
        Some(v)
    }
    fn string(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut v = self.hex()?;
                            if (0xd800..0xdc00).contains(&v) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                v = 0x10000 + ((v - 0xd800) << 10) + self.hex()?.checked_sub(0xdc00)?;
                            }
                            char::from_u32(v).unwrap_or('\u{fffd}')
                        }
                        c => c as char,
                    };
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_documents_and_escapes() {
        let v = parse(r#" {"a":[1,-2.5e1,null,true],"b":{"c":"\u00e9\ud83d\ude00\n"}} "#).unwrap();
        let list = Value::List(vec![Value::Num(1.0), Value::Num(-25.0), Value::Nil, Value::Bool(true)]);
        let text = Value::Map(vec![("c".into(), Value::Text("é😀\n".into()))]);
        assert_eq!(v, Value::Map(vec![("a".into(), list), ("b".into(), text)]));
    }

    #[test]
    fn rejects_broken_and_plain_text() {
        for t in ["{", "[1,]", "{\"a\" 1}", "hello", "42", "[1] x", "\"open"] {
            assert_eq!(parse(t), None, "{t}");
        }
    }
}
