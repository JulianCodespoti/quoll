//! The last, data-only overlay. The editor works on a copy of the same text an agent would edit.
//! Never write back a Lua table: that would lose functions, comments and inherited settings.
use super::*;
use std::fs;
use std::io::{ErrorKind, Write};

pub const FILE: &str = "appearance.ini";

#[derive(Default)]
pub struct Appearance {
    pub raw: String,
    pub saved: String,
    pub error: Option<String>,
    pub editor: Option<Table>,
    pub layer: Option<Table>,
}

pub fn read() -> Result<String, String> {
    let Some(dir) = home() else { return Ok(String::new()) };
    match fs::read_to_string(dir.join(FILE)) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

/// One rename per gesture, never a partially written file. Don't clobber a concurrent edit.
pub fn save(before: &str, text: &str) -> Result<(), String> {
    let dir = home().ok_or("No personal settings folder")?;
    if read()? != before {
        return Err("Appearance changed on disk. Reload before editing.".into());
    }
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".appearance-{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let result = file.write_all(text.as_bytes());
        drop(file);
        let result = result.and_then(|_| fs::rename(&tmp, dir.join(FILE)));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    };
    crate::rights::as_user(write).flatten().map_err(|e| format!("{FILE}: {e}"))
}

impl Script {
    fn looks(&self) -> Result<Table, String> {
        evaluate(&self.lua, &self.dir.join("looks.lua"), "looks.lua")
    }

    fn parse(&self, raw: &str) -> Result<Option<Table>, String> {
        if raw.is_empty() {
            return Ok(None);
        }
        let looks = match &self.appearance.editor {
            Some(t) => t.clone(),
            None => self.looks()?,
        };
        guarded(|| looks.get::<Function>("parse")?.call(raw.trim_start_matches('\u{feff}'))).map(Some)
    }

    pub fn initial(&mut self) -> Result<(), String> {
        let raw = read()?;
        self.appearance.layer = self.parse(&raw)?;
        self.appearance.saved.clone_from(&raw);
        self.appearance.raw = raw;
        Ok(())
    }

    /// Validate all three tables before retiring any part of the last good look.
    pub fn change(&mut self, raw: String, current: &Layout) -> Result<(Layout, wm::Settings), String> {
        let layer = self.parse(&raw)?;
        let palette = self.overlay("theme.lua", layer.as_ref())?;
        let places = self.overlay("layout.lua", layer.as_ref())?;
        let settings = self.overlay("windows.lua", layer.as_ref())?;
        let theme = Self::theme_from(&palette)?;
        let layout = Self::layout_from(&places)?;
        if layout != *current {
            for name in layout.main.iter().chain(&layout.other).flatten() {
                if !current.main.iter().chain(&current.other).flatten().any(|n| n == name) {
                    self.load_widget(name)?;
                }
            }
        }
        let windows = Self::windows_from(&settings, &theme)?;
        // Reuse the validated snapshot. Reading all three files again could race the next save.
        if let Some(model) = &self.appearance.editor {
            Self::populate(model, &raw, layer.as_ref(), palette, places, settings)?;
        }
        self.appearance.layer = layer;
        self.theme = theme;
        self.appearance.raw = raw;
        self.appearance.error = None;
        Ok((layout, windows))
    }

    /// Only the open editor needs the swatches, directory listing and control state.
    pub fn customise(&mut self, preview: bool) -> Result<Widget, String> {
        let t = evaluate(&self.lua, &self.dir.join("customise.lua"), "customise.lua")?;
        let widget = self.bare("appearance", &t)?;
        let model = self.looks()?;
        let mut names = BTreeSet::new();
        for dir in std::iter::once(self.dir.clone()).chain(home()) {
            for file in fs::read_dir(dir.join("widgets")).into_iter().flatten().flatten() {
                let path = file.path();
                if path.extension().is_some_and(|s| s == "lua") && path.is_file() {
                    if let Some(n) = path.file_stem().and_then(|s| s.to_str()) {
                        names.insert(n.to_string());
                    }
                }
            }
        }
        guarded(|| {
            model.set("widgets", names.into_iter().collect::<Vec<_>>())?;
            model.set("preview", preview)?;
            model.set("original", self.appearance.raw.as_str())
        })?;
        Self::populate(
            &model,
            &self.appearance.raw,
            self.appearance.layer.as_ref(),
            self.eval("theme.lua")?,
            self.eval("layout.lua")?,
            self.eval("windows.lua")?,
        )?;
        self.appearance.editor = Some(model);
        Ok(widget)
    }

    fn populate(
        model: &Table,
        raw: &str,
        layer: Option<&Table>,
        theme: Table,
        layout: Table,
        windows: Table,
    ) -> Result<(), String> {
        guarded(|| {
            model.set("theme", theme)?;
            model.set("layout", layout)?;
            model.set("windows", windows)?;
            model.set("raw", raw)?;
            model.set("preset", layer.and_then(|l| l.get::<String>("preset").ok()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        art::Art,
        icons::Icons,
        text::Fonts,
        ui::{Draw, Kit},
    };

    fn shell() -> Script {
        Script::new(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../shell")).unwrap()
    }

    #[test]
    fn edits_are_atomic_and_keep_inherited_lists_and_rules() {
        let mut s = shell();
        let base = s.load_layout().unwrap();
        let rules = s.load_windows().unwrap().rules.len();
        let raw = "# mine\npreset = Pearl\nbar_position = bottom\nbar_height = 43\naccent = #adefab\nother_right = weather, ...\ncenter =\ngame = clock\nleft = clock, workspaces\n";
        let (now, w) = s.change(raw.into(), &base).unwrap();
        assert_eq!(now.main[0], ["clock", "workspaces"]);
        assert!(now.main[1].is_empty());
        assert_eq!(now.other[2][0], "weather");
        assert_eq!(now.other[2][1..], base.other[2]);
        assert_eq!(now.game.as_deref().unwrap(), ["clock"]);
        assert_eq!((w.top, w.bottom, w.gaps.border, w.rules.len()), (0., 53., 1, rules));
        assert_eq!(w.ring.0, Color::parse("#adefab").unwrap());
        for bad in [
            "preset = Unknown",
            "motion = 0/0",
            "bar_position = left",
            "bar_height = 2000",
            "border = -1",
            "font_scale = 0",
            "accent = #g00",
            "a = 1",
            "blur = 1\nblur = 2",
            "right = ../clock",
            "left = clock",
            "right = not_a_widget",
        ] {
            assert!(s.change(bad.into(), &now).is_err(), "{bad}");
            assert_eq!(s.appearance.raw, raw);
            assert_eq!(s.theme.number("bar_height"), 43.);
            assert!(s.load_layout().unwrap() == now);
        }
        let (back, w) = s.change(String::new(), &now).unwrap();
        assert!(back == base);
        assert_eq!((w.top, w.bottom), (42., 0.));
    }

    #[test]
    fn editor_keeps_comments_and_widget_choices_across_presets() {
        let s = shell();
        let edit: Function = s.looks().unwrap().get("edit").unwrap();
        let source = "# keep\npreset = Pearl\naccent = #ffffff\nleft = clock\n";
        let change = s.lua.create_table().unwrap();
        change.set("preset", "Carbon").unwrap();
        change.set("_preset", true).unwrap();
        let new: String = edit.call((source, change)).unwrap();
        assert_eq!(new, "# keep\npreset = Carbon\nleft = clock\n");
        assert_eq!(edit.call::<String>((new, s.lua.create_table().unwrap(), true)).unwrap(), "# keep\n");
    }

    #[test]
    fn all_looks_and_editor_pages_fit_at_fractional_scale() {
        let mut s = shell();
        let base = s.load_layout().unwrap();
        let mut editor = s.customise(true).unwrap();
        let mut kit = Kit {
            fonts: Fonts::new(&assets().join("Inter.ttc")).unwrap(),
            icons: Icons::new(assets().join("icons.tsv")),
            art: Art::default(),
            scale: 1.25,
        };
        for look in ["Orbit", "Pearl", "Ember", "Carbon", "Lagoon", "Iris"] {
            let (_, w) = s.change(format!("preset = {look}"), &base).unwrap();
            assert_eq!(w.motion, look != "Carbon");
            kit.fonts.select(&s.theme.font, s.theme.number("font_scale"));
            for page in ["Looks", "Style", "Windows", "Bar", "Widgets"] {
                let mut tree = s.panel(&mut editor, Value::Text(page.into()), 1).unwrap().unwrap();
                tree.width = Some(editor.panel_width);
                let (w, h) = kit.measure(&tree, editor.panel_width * kit.scale);
                let scene = kit.scene("appearance", &tree, w, h);
                assert!(scene.hits.len() > 8);
                for i in scene.items {
                    let r = i.rect;
                    assert!(
                        r.x >= 0 && r.y >= 0 && r.right() <= scene.w && r.bottom() <= scene.h,
                        "{look} {page}: {i:?}"
                    );
                    if let Draw::Text { text, style, .. } = &i.draw {
                        assert!(kit.fonts.line(text, *style).width <= r.w as f32 + 1., "{look} {page}: {i:?}");
                    }
                }
            }
        }
    }
}
