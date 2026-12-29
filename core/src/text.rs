//! Text. DirectWrite shapes and rasterises; glyph masks and shaped lines are cached here.

use crate::gfx::{Canvas, Color, Image, Mask, over};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::rc::Rc;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, Ref, Result, implement, w};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Style {
    /// Quarter pixels, already scaled for the display.
    pub size: u32,
    pub weight: u16,
    /// Digits of equal width, for values that change.
    pub tabular: bool,
}

impl Style {
    pub fn new(px: f32, weight: u16, tabular: bool) -> Style {
        Style { size: (px * 4.0).round() as u32, weight, tabular }
    }
}

struct Glyph {
    face: u16,
    id: u16,
    x: f32,
}

pub struct Line {
    glyphs: Vec<Glyph>,
    size: f32,
    pub width: f32,
    /// Baseline below the top of the line box.
    pub ascent: f32,
    pub height: f32,
}

pub struct Fonts {
    family: String,
    scale: f32,
    factory: IDWriteFactory5,
    collection: Option<IDWriteFontCollection1>,
    tabular: IDWriteTypography,
    formats: HashMap<(u32, u16), IDWriteTextFormat>,
    faces: Vec<IDWriteFontFace>,
    lines: HashMap<(String, Style), Rc<Line>>,
    masks: HashMap<(u16, u16, u32, u8), Rc<Mask>>,
    /// Whether each face has glyphs in colour, and those drawn so far, with where they begin.
    colored: Vec<bool>,
    pictures: HashMap<(u16, u16, u32), Option<Rc<(i32, i32, Image)>>>,
}

/// The glyphs of a line, with their faces and places.
struct Glyphs(Rc<RefCell<Vec<(IDWriteFontFace, u16, f32)>>>);

// Interfaces have to be ready for any thread. DirectWrite calls this one only on the thread that draws, while that waits for it.
unsafe impl Send for Glyphs {}
unsafe impl Sync for Glyphs {}

#[implement(IDWriteTextRenderer)]
struct Collector(Glyphs);

impl IDWritePixelSnapping_Impl for Collector_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const c_void, m: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *m = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Collector_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        _: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            let run = &*run;
            let Some(face) = (*run.fontFace).clone() else { return Ok(()) };
            let mut pen = x;
            for i in 0..run.glyphCount as usize {
                let shift = if run.glyphOffsets.is_null() { 0.0 } else { (*run.glyphOffsets.add(i)).advanceOffset };
                self.0.0.borrow_mut().push((face.clone(), *run.glyphIndices.add(i), pen + shift));
                pen += *run.glyphAdvances.add(i);
            }
        }
        Ok(())
    }
    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
}

impl Fonts {
    /// Uses the Inter file shipped with the shell; Segoe UI Variable stands in when it is missing.
    pub fn new(inter: &Path) -> Result<Fonts> {
        unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let load = || -> Result<IDWriteFontCollection1> {
                let builder = factory.CreateFontSetBuilder()?;
                builder.AddFontFile(&factory.CreateFontFileReference(&HSTRING::from(inter), None)?)?;
                factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)
            };
            let collection = load().ok();
            let tabular = factory.CreateTypography()?;
            tabular.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            Ok(Fonts {
                family: "Inter".into(),
                scale: 1.0,
                factory,
                collection,
                tabular,
                formats: HashMap::new(),
                faces: Vec::new(),
                lines: HashMap::new(),
                masks: HashMap::new(),
                colored: Vec::new(),
                pictures: HashMap::new(),
            })
        }
    }

    /// A face index is local to one family. No shaped lines outlive a redraw.
    pub fn select(&mut self, family: &str, scale: f32) {
        if (self.family.as_str(), self.scale) == (family, scale) {
            return;
        }
        self.family = family.into();
        self.scale = scale;
        self.lines.clear();
        self.formats.clear();
        self.faces.clear();
        self.colored.clear();
        self.pictures.clear();
        self.masks.clear();
    }

    fn format(&mut self, s: Style) -> Result<IDWriteTextFormat> {
        if let Some(f) = self.formats.get(&(s.size, s.weight)) {
            return Ok(f.clone());
        }
        let px = s.size as f32 / 4.0;
        let inter = self.family.eq_ignore_ascii_case("Inter");
        let installed = HSTRING::from(self.family.as_str());
        let family = match (&self.collection, px >= 20.0) {
            _ if !inter => windows::core::PCWSTR(installed.as_ptr()),
            (Some(_), true) => w!("Inter Display"),
            (Some(_), false) => w!("Inter"),
            (None, _) => w!("Segoe UI Variable Text"),
        };
        let f = unsafe {
            let c: Option<IDWriteFontCollection> =
                self.collection.as_ref().filter(|_| inter).and_then(|c| c.cast().ok());
            let f = self.factory.CreateTextFormat(
                family,
                c.as_ref(),
                DWRITE_FONT_WEIGHT(s.weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px,
                w!("en-us"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f
        };
        self.formats.insert((s.size, s.weight), f.clone());
        Ok(f)
    }

    pub fn line(&mut self, text: &str, s: Style) -> Rc<Line> {
        // The cache is emptied rather than aged: refilling it costs well under a millisecond.
        if self.lines.len() > 600 {
            self.lines.clear();
        }
        let s = Style { size: (s.size as f32 * self.scale).round() as u32, ..s };
        let key = (text.to_string(), s);
        if let Some(l) = self.lines.get(&key) {
            return l.clone();
        }
        let px = s.size as f32 / 4.0;
        let line = Rc::new(self.shape(text, s).unwrap_or(Line {
            glyphs: Vec::new(),
            size: px,
            width: 0.0,
            ascent: px,
            height: px * 1.25,
        }));
        self.lines.insert(key, line.clone());
        line
    }

    fn shape(&mut self, text: &str, s: Style) -> Result<Line> {
        let format = self.format(s)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        let found = Rc::new(RefCell::new(Vec::new()));
        let mut size = DWRITE_TEXT_METRICS::default();
        let mut metrics = [DWRITE_LINE_METRICS::default(); 1];
        unsafe {
            let layout = self.factory.CreateTextLayout(&wide, &format, 100_000.0, 1000.0)?;
            if s.tabular {
                layout
                    .SetTypography(&self.tabular, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 })?;
            }
            layout.GetMetrics(&mut size)?;
            let mut n = 0;
            let _ = layout.GetLineMetrics(Some(&mut metrics), &mut n);
            let renderer: IDWriteTextRenderer = Collector(Glyphs(found.clone())).into();
            layout.Draw(None, &renderer, 0.0, 0.0)?;
        }
        let glyphs = found
            .take()
            .into_iter()
            .map(|(face, id, x)| {
                let i = self.faces.iter().position(|f| *f == face).unwrap_or_else(|| {
                    self.colored
                        .push(face.cast::<IDWriteFontFace2>().is_ok_and(|f| unsafe { f.IsColorFont() }.as_bool()));
                    self.faces.push(face);
                    self.faces.len() - 1
                });
                Glyph { face: i as u16, id, x }
            })
            .collect();
        Ok(Line {
            glyphs,
            size: s.size as f32 / 4.0,
            width: size.widthIncludingTrailingWhitespace,
            ascent: metrics[0].baseline,
            height: metrics[0].height,
        })
    }

    /// Breaks a text into lines at its spaces. Whatever does not fit into `most` of them stays in the last, which is cut
    /// when it is drawn.
    pub fn wrap(&mut self, text: &str, s: Style, width: f32, most: usize) -> Vec<String> {
        let mut out: Vec<String> = vec![String::new()];
        for word in text.split_whitespace() {
            let last = out.last_mut().unwrap();
            let longer = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
            let full = !last.is_empty() && out.len() < most && self.line(&longer, s).width > width + 0.5;
            if full {
                out.push(word.into());
            } else {
                *out.last_mut().unwrap() = longer;
            }
        }
        out
    }

    /// The longest start of `text` that fits `width`, ending in an ellipsis when it was cut.
    pub fn fit(&mut self, text: &str, s: Style, width: f32) -> Rc<Line> {
        let whole = self.line(text, s);
        if whole.width <= width + 0.5 {
            return whole;
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut low, mut high) = (0, chars.len());
        while low < high {
            let mid = (low + high).div_ceil(2);
            let part = chars[..mid].iter().collect::<String>().trim_end().to_string() + "…";
            if self.line(&part, s).width <= width {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        self.line(&(chars[..low].iter().collect::<String>().trim_end().to_string() + "…"), s)
    }

    /// The same for a path, where the last folders say the most: it is cut in front of them.
    pub fn fit_path(&mut self, text: &str, s: Style, width: f32) -> Rc<Line> {
        if !text.contains('\\') || self.line(text, s).width <= width + 0.5 {
            return self.fit(text, s, width);
        }
        let ends: Vec<String> = text.match_indices('\\').skip(1).map(|(i, _)| format!("…{}", &text[i..])).collect();
        let fitting = ends.iter().find(|e| self.line(e, s).width <= width).cloned();
        self.fit(&fitting.or(ends.last().cloned()).unwrap_or(text.into()), s, width)
    }

    fn glyph(&mut self, face: u16, id: u16, size: f32, sub: u8) -> Rc<Mask> {
        let key = (face, id, (size * 4.0) as u32, sub);
        if let Some(m) = self.masks.get(&key) {
            return m.clone();
        }
        let m = Rc::new(self.raster(face, id, size, sub).unwrap_or_default());
        self.masks.insert(key, m.clone());
        m
    }

    fn raster(&self, face: u16, id: u16, size: f32, sub: u8) -> Result<Mask> {
        unsafe {
            let mut run = DWRITE_GLYPH_RUN {
                fontFace: std::mem::ManuallyDrop::new(Some(self.faces[face as usize].clone())),
                fontEmSize: size,
                glyphCount: 1,
                glyphIndices: &id,
                ..Default::default()
            };
            let plain: IDWriteFactory2 = self.factory.cast()?;
            let made = plain.CreateGlyphRunAnalysis(
                &run,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_GRID_FIT_MODE_DISABLED,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                sub as f32 / 4.0,
                0.0,
            );
            std::mem::ManuallyDrop::drop(&mut run.fontFace);
            let made = made?;
            let b = made.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let (w, h) = (b.right - b.left, b.bottom - b.top);
            let mut cover = vec![0u8; (w * h).max(0) as usize];
            if !cover.is_empty() {
                made.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &b, &mut cover)?;
            }
            Ok(Mask { left: b.left, top: b.top, w, h, cover })
        }
    }

    /// A glyph in colour, such as an emoji: layers of one colour each, laid over each other.
    fn picture(&mut self, face: u16, id: u16, size: f32) -> Option<Rc<(i32, i32, Image)>> {
        let key = (face, id, (size * 4.0) as u32);
        if let Some(p) = self.pictures.get(&key) {
            return p.clone();
        }
        let p = self.layers(face, id, size).ok().flatten().map(Rc::new);
        self.pictures.insert(key, p.clone());
        p
    }

    fn layers(&self, face: u16, id: u16, size: f32) -> Result<Option<(i32, i32, Image)>> {
        let mut found: Vec<(windows::Win32::Foundation::RECT, Vec<u8>, Color)> = Vec::new();
        unsafe {
            let plain: IDWriteFactory2 = self.factory.cast()?;
            let mut run = DWRITE_GLYPH_RUN {
                fontFace: std::mem::ManuallyDrop::new(Some(self.faces[face as usize].clone())),
                fontEmSize: size,
                glyphCount: 1,
                glyphIndices: &id,
                ..Default::default()
            };
            let layers = plain.TranslateColorGlyphRun(0.0, 0.0, &run, None, DWRITE_MEASURING_MODE_NATURAL, None, 0);
            std::mem::ManuallyDrop::drop(&mut run.fontFace);
            // Many glyphs of such a font have no colours after all.
            let Ok(layers) = layers else { return Ok(None) };
            while layers.MoveNext()?.as_bool() {
                let l = &*layers.GetCurrentRun()?;
                let made = plain.CreateGlyphRunAnalysis(
                    &l.glyphRun,
                    None,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                    DWRITE_MEASURING_MODE_NATURAL,
                    DWRITE_GRID_FIT_MODE_DISABLED,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    l.baselineOriginX,
                    l.baselineOriginY,
                )?;
                let b = made.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
                let area = (b.right - b.left).max(0) * (b.bottom - b.top).max(0);
                if area > 0 {
                    let mut cover = vec![0u8; area as usize];
                    made.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &b, &mut cover)?;
                    let part = |v: f32| (v * 255.0).round() as u8;
                    let c = l.runColor;
                    // This number stands for the colour of the text.
                    let c = if l.paletteIndex == 0xffff {
                        Color::rgb(245, 246, 249)
                    } else {
                        Color { a: part(c.a), ..Color::rgb(part(c.r), part(c.g), part(c.b)) }
                    };
                    found.push((b, cover, c));
                }
            }
        }
        let Some(first) = found.first().map(|f| f.0) else { return Ok(None) };
        let all = found.iter().fold(first, |a, (b, ..)| windows::Win32::Foundation::RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        });
        let (w, h) = (all.right - all.left, all.bottom - all.top);
        let mut px = vec![0u32; (w * h) as usize];
        for (b, cover, color) in found {
            let wide = b.right - b.left;
            for (n, c) in cover.iter().enumerate().filter(|(_, c)| **c > 0) {
                let (x, y) = (n as i32 % wide + b.left - all.left, n as i32 / wide + b.top - all.top);
                let d = &mut px[(y * w + x) as usize];
                *d = over(*d, color.premul(*c as u32));
            }
        }
        Ok(Some((all.left, all.top, Image { w, h, px })))
    }

    /// Emoji on show take room; they go when their list closes.
    pub fn rest(&mut self) {
        if self.pictures.len() > 40 {
            self.pictures.clear();
        }
    }

    /// Draws a line with its top left corner at `x`, `y`.
    pub fn draw(&mut self, c: &mut Canvas, line: &Line, x: f32, y: f32, color: Color) {
        let base = (y + line.ascent).round() as i32;
        for g in &line.glyphs {
            let at = ((x + g.x) * 4.0).round() as i32;
            if self.colored[g.face as usize] {
                if let Some(p) = self.picture(g.face, g.id, line.size) {
                    c.image_faded(&p.2, at.div_euclid(4) + p.0, base + p.1, 0.0, color.a as f32 / 255.0);
                    continue;
                }
            }
            let m = self.glyph(g.face, g.id, line.size, at.rem_euclid(4) as u8);
            c.mask(&m, at.div_euclid(4), base, color);
        }
    }
}
