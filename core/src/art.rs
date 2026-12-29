//! Pictures by name, at whatever size they are shown: app icons, tray icons and album covers.
//!
//! `app:12` is the 12th app of the list, `exe:C:\...` the icon of a program that is not in it. Both
//! stay on disk; only the sizes in use are in memory. `shot:...` is the small picture of a screenshot, `wall:...` that of a wallpaper. Anything else was handed over with `put`.

use crate::gfx::Image;
use crate::{helper, shots};
use std::collections::{HashMap, HashSet};
use std::os::windows::fs::FileExt;
use std::rc::Rc;

/// Side of the icons on disk, in pixels.
pub const FULL: i32 = 96;
const BYTES: usize = (FULL * FULL * 4) as usize;

#[derive(Default)]
pub struct Art {
    whole: HashMap<String, Rc<Image>>,
    sized: HashMap<(String, i32, i32), Rc<Image>>,
    asked: HashSet<String>,
}

impl Art {
    pub fn put(&mut self, key: String, image: Image) {
        // A tray icon's name ends with a count that rises with every change; drop its predecessors.
        if let Some((stem, _)) = key.strip_prefix("tray:").and_then(|k| k.rsplit_once(':')) {
            let stem = format!("tray:{stem}:");
            self.whole.retain(|k, _| !k.starts_with(&stem));
            self.sized.retain(|(k, ..), _| !k.starts_with(&stem));
        }
        self.sized.retain(|(k, ..), _| *k != key);
        self.whole.insert(key, Rc::new(image));
    }

    /// The app list changed, and with it what the numbers mean.
    pub fn forget(&mut self) {
        self.sized.retain(|(k, ..), _| !k.starts_with("app:") && !k.starts_with("exe:"));
        self.asked.clear();
    }

    /// The largest version there is. Not kept.
    pub fn whole(&mut self, key: &str) -> Option<Rc<Image>> {
        if let Some(i) = self.whole.get(key) {
            return Some(i.clone());
        }
        if let Some(mark) = key.strip_prefix("shot:") {
            let (w, h) = shots::size();
            let raw = std::fs::read(shots::pixels(mark)).ok().filter(|b| b.len() == (w * h * 4) as usize)?;
            return Some(Rc::new(Image { w, h, px: helper::words(&raw) }));
        }
        if let Some(id) = key.strip_prefix("clip:").and_then(|i| i.parse().ok()) {
            let k = shots::scale();
            let (w, h) =
                ((crate::clips::SMALL.0 as f32 * k).round() as i32, (crate::clips::SMALL.1 as f32 * k).round() as i32);
            let raw = std::fs::read(crate::clips::small(id)).ok().filter(|b| b.len() == (w * h * 4) as usize)?;
            return Some(Rc::new(Image { w, h, px: helper::words(&raw) }));
        }
        if let Some(file) = key.strip_prefix("wall:") {
            let (w, h) = helper::DESK;
            let Some(raw) = std::fs::read(helper::desk_file(file)).ok().filter(|b| b.len() == (w * h * 4) as usize)
            else {
                if self.asked.insert(key.into()) {
                    helper::fetch_desk(file);
                }
                return None;
            };
            return Some(Rc::new(Image { w, h, px: helper::words(&raw) }));
        }
        let mut raw = vec![0; BYTES];
        if let Some(n) = key.strip_prefix("app:") {
            let n: u64 = n.parse().ok()?;
            let f = std::fs::File::open(helper::cache().join("icons.bin")).ok()?;
            (f.seek_read(&mut raw, n * BYTES as u64).ok()? == BYTES).then_some(())?;
        } else {
            let exe = key.strip_prefix("exe:")?;
            let file = helper::icon_file(exe);
            match std::fs::read(&file) {
                Ok(b) if b.len() == BYTES => raw = b,
                _ => {
                    if self.asked.insert(key.into()) {
                        helper::fetch_icon(exe);
                    }
                    return None;
                }
            }
        }
        Some(Rc::new(Image { w: FULL, h: FULL, px: helper::words(&raw) }))
    }

    /// Large pictures go when nobody looks at them; they are on disk.
    pub fn rest(&mut self) {
        self.sized.retain(|(k, ..), _| !k.starts_with("shot:") && !k.starts_with("clip:") && !k.starts_with("wall:"));
    }

    pub fn get(&mut self, key: &str, w: i32, h: i32) -> Option<Rc<Image>> {
        let at = (key.to_string(), w, h);
        if let Some(i) = self.sized.get(&at) {
            return Some(i.clone());
        }
        let mut whole = self.whole(key)?;
        // A wallpaper fills its monitor, however that is shaped, and what is too much at the sides goes.
        if key.starts_with("wall:") && w > 0 && h > 0 {
            let (cw, ch) = if whole.w * h > whole.h * w {
                ((whole.h * w / h).max(1), whole.h)
            } else {
                (whole.w, (whole.w * h / w).max(1))
            };
            let (x, y) = ((whole.w - cw) / 2, (whole.h - ch) / 2);
            let px = (y..y + ch)
                .flat_map(|r| whole.px[(r * whole.w + x) as usize..(r * whole.w + x + cw) as usize].iter().copied())
                .collect();
            whole = Rc::new(Image { w: cw, h: ch, px });
        }
        let image = if whole.w > w && h > 0 { Rc::new(helper::shrink(&whole, w, h)) } else { whole };
        if self.sized.len() >= 64 {
            self.sized.clear();
        }
        self.sized.insert(at, image.clone());
        Some(image)
    }
}
