//! The emoji and the words that find them, from shell/assets/emoji.tsv. In memory only while they are on show.

use crate::helper;
use std::collections::HashMap;

pub struct One {
    pub char: String,
    pub name: String,
    pub group: String,
    words: String,
}

#[derive(Default)]
pub struct Emoji {
    pub all: Vec<One>,
    /// How often each was used, most first.
    used: Vec<(String, u32)>,
}

const FILE: &str = "emoji.tsv";
/// Those used most come first, two lines of them.
/// Those people use most, first one first, after the counts Unicode publishes. They come before the others that answer to a word.
const LOVED: &str = "😂 ❤️ 🤣 👍 😭 🙏 😘 🥰 😍 😊 🎉 😁 💕 🥺 😅 🔥 ☺️ 🤦 🤷 🙄 😆 🤗 😉 🎂 🤔 👏 🙂 😳 🥳 😎 👌 💜 😔 💪 ✨ 💖 👀 😋 😏 😢 👉 💗 😩 💯 🌹 💞 🎈 💙 😃 😡 💐 😜 🙈 🤞 😄 🤤 🙌 🤪 😀 💋 💀 👇 💔 😌 💓 🤩 🙃 😬 😱 😴 🤭 😐 🌞 😒 😇 🌸 😈 🎶 ✌️ 🎊 🥵 😞 💚 ☀️ 🖤 💰 😚 👑 🎁 💥 🙋 😑 🥴 👈 💩 ✅ 👋 🤮 😤 🤢 🌟 ❗ 😥 🌈 💛 😝 😫 😲 🖕 ❌ 🧡 ☕ 🤘";
pub const ACROSS: usize = 12;
pub const FAVOURITES: usize = 2 * ACROSS;

impl Emoji {
    pub fn load() -> Emoji {
        let text = std::fs::read_to_string(crate::script::assets().join("emoji.tsv")).unwrap_or_default();
        let one = |l: &str| {
            let mut p = l.split('\t');
            Some(One {
                char: p.next()?.into(),
                name: p.next()?.into(),
                group: p.next()?.into(),
                words: p.next()?.into(),
            })
        };
        let used = std::fs::read_to_string(helper::cache().join(FILE)).unwrap_or_default();
        let used = used
            .lines()
            .filter_map(|l| l.split_once('\t').and_then(|(n, c)| Some((c.to_string(), n.parse().ok()?))))
            .collect();
        Emoji { all: text.lines().filter_map(one).collect(), used }
    }

    pub fn used(&mut self, char: &str) {
        match self.used.iter_mut().find(|u| u.0 == char) {
            Some(u) => u.1 += 1,
            None => self.used.push((char.into(), 1)),
        }
        self.used.sort_by_key(|u| std::cmp::Reverse(u.1));
        let _ = helper::keep(
            FILE,
            self.used.iter().take(200).map(|(c, n)| format!("{n}\t{c}\n")).collect::<String>().as_bytes(),
        );
    }

    /// Numbers of those that answer, best first. Without words: the favourites, then all.
    pub fn find(&self, words: &str) -> Vec<usize> {
        let place: HashMap<&str, usize> = self.used.iter().enumerate().map(|(i, u)| (u.0.as_str(), i)).collect();
        let words = words.trim().to_lowercase();
        if words.is_empty() {
            let mut first: Vec<usize> =
                (0..self.all.len()).filter(|i| place.contains_key(self.all[*i].char.as_str())).collect();
            first.sort_by_key(|i| place[self.all[*i].char.as_str()]);
            first.truncate(FAVOURITES);
            first.extend((0..self.all.len()).filter(|i| !first.contains(i)).collect::<Vec<_>>());
            return first;
        }
        let starts = |text: &str, w: &str| text.split(|c: char| !c.is_alphanumeric()).any(|p| p.starts_with(w));
        let loved: HashMap<&str, usize> = LOVED.split(' ').enumerate().map(|(i, c)| (c, i)).collect();
        let mut out: Vec<(u32, usize, usize)> = Vec::new();
        for (i, e) in self.all.iter().enumerate() {
            let score = if e.name == words {
                0
            } else if e.name.starts_with(&words) {
                1
            } else if words.split_whitespace().all(|w| starts(&e.name, w)) {
                2
            } else if words.split_whitespace().all(|w| starts(&e.name, w) || starts(&e.words, w)) {
                3
            } else {
                continue;
            };
            // The user's own come first, then what everybody uses. Only an exact name beats the latter.
            let c = e.char.as_str();
            out.push(match (place.get(c), loved.get(c)) {
                (Some(n), _) => (0, *n, i),
                _ if score == 0 => (1, 0, i),
                (_, Some(n)) => (2, *n, i),
                _ => (2 + score, 0, i),
            });
        }
        out.sort();
        out.into_iter().map(|o| o.2).take(ACROSS * 8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_answer_to_their_name_and_to_other_words() {
        let one =
            |c: &str, n: &str, w: &str| One { char: c.into(), name: n.into(), group: "x".into(), words: w.into() };
        let e = Emoji {
            all: vec![
                one("a", "face with tears of joy", "laugh lol haha"),
                one("b", "rocket", "space launch"),
                one("c", "joystick", "game"),
            ],
            used: vec![("c".into(), 3)],
        };
        assert_eq!(e.find("rocket"), [1]);
        assert_eq!(e.find("lol"), [0]);
        assert_eq!(e.find("joy")[0], 2);
        assert_eq!(e.find("")[0], 2);
        let e = Emoji {
            all: vec![
                one("💘", "heart with arrow", "love"),
                one("❤️", "red heart", "love"),
                one("🚒", "fire engine", ""),
                one("🔥", "fire", ""),
            ],
            used: Vec::new(),
        };
        assert_eq!((e.find("heart")[0], e.find("love")[0], e.find("fire")[0]), (1, 1, 3));
        assert!(e.find("zebra").is_empty());
    }
}
