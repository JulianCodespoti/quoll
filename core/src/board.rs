//! A sheet over one monitor with live copies of windows on it, at any size: what the overview is made of. Windows'
//! compositor draws all of it; this process holds a few kilobytes.

use crate::gfx::{Color, Rect};
use crate::stage::{between, ease, show, vanish};
use crate::tile::Key;
use crate::win::{Id, Surface};
use crate::wnd::hwnd;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// What a piece shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Of {
    /// The plain dark ground.
    Ground,
    /// One of the four corners cut off a card, from left to right and top to bottom.
    Corner(usize),
    /// A part of the wallpaper, given in screen pixels.
    Wall(Rect),
    Window(Key),
}

/// One copy, and where it goes. Rectangles are in screen pixels.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub of: Of,
    pub from: Rect,
    pub to: Rect,
    pub fade: (f32, f32),
}

struct Placed {
    piece: Piece,
    copy: isize,
    last: Option<(Rect, u8)>,
}

pub struct Board {
    window: HWND,
    area: Rect,
    /// The ground and the corners, drawn once.
    swatch: Surface,
    corner: i32,
    placed: Vec<Placed>,
    start: Instant,
    time: f32,
    pub shown: bool,
}

impl Board {
    pub fn new(area: Rect, ground: Color, corner: i32) -> Board {
        crate::win::class(w!("TileshellBoard"));
        let ex = WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let window = unsafe {
            CreateWindowExW(
                ex,
                w!("TileshellBoard"),
                None,
                WS_POPUP,
                area.x,
                area.y,
                area.w,
                area.h,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap_or_default();
        unsafe {
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(window, GWLP_USERDATA, Id::Board.pack());
        }
        let mut swatch = Surface::new(Id::Ring, Rect::new(-20_000, -18_000, 5 * (corner + 4), corner), true);
        let wide = swatch.w;
        let c = swatch.canvas();
        for n in 0..5 {
            for y in 0..corner {
                for x in 0..corner {
                    // How much of the pixel lies outside the round corner; the fifth piece is all ground.
                    let (cx, cy) =
                        (if n % 2 == 0 { corner as f32 } else { 0.0 }, if n < 2 { corner as f32 } else { 0.0 });
                    let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) - corner as f32;
                    let cover = if n == 4 { 1.0 } else { (d + 0.5).clamp(0.0, 1.0) };
                    c.px[(y * wide + n * (corner + 4) + x) as usize] = ground.premul((cover * 255.0) as u32);
                }
            }
        }
        swatch.present(Rect::new(0, 0, wide, corner));
        Board { window, area, swatch, corner, placed: Vec::new(), start: Instant::now(), time: 1.0, shown: false }
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    /// Lays out these pieces, the lowest first, and lets them glide there. Pieces that were there already go
    /// on from where they are.
    pub fn lay(&mut self, pieces: &[Piece], time: f32) {
        let t = self.progress();
        let old = std::mem::take(&mut self.placed);
        let (vx, vy) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
        let desk = unsafe { FindWindowW(w!("Progman"), None) }.unwrap_or_default();
        let c = self.corner;
        for p in pieces {
            let (source, part) = match p.of {
                Of::Ground => (self.swatch.hwnd.unwrap_or_default(), Some(Rect::new(4 * (c + 4) + 2, 2, c - 4, c - 4))),
                Of::Corner(n) => (self.swatch.hwnd.unwrap_or_default(), Some(Rect::new(n as i32 * (c + 4), 0, c, c))),
                Of::Wall(r) => (desk, Some(r.shift(-vx, -vy))),
                Of::Window(k) => (hwnd(k), None),
            };
            let Ok(copy) = (unsafe { DwmRegisterThumbnail(self.window, source) }) else { continue };
            if part.is_some() {
                show(copy, Rect::new(0, 0, 1, 1), 0, part);
                vanish(copy);
            }
            let mut piece = *p;
            if let (Of::Window(_), Some(o)) = (p.of, old.iter().find(|o| o.piece.of == p.of)) {
                (piece.from, piece.fade.0) =
                    (between(o.piece.from, o.piece.to, t), o.piece.fade.0 + (o.piece.fade.1 - o.piece.fade.0) * t);
            }
            self.placed.push(Placed { piece, copy, last: None });
        }
        (self.start, self.time) = (Instant::now(), crate::glide::duration(time));
        self.step();
        for o in old {
            let _ = unsafe { DwmUnregisterThumbnail(o.copy) };
        }
        if !self.shown {
            self.shown = true;
            let a = self.area;
            let _ = unsafe {
                SetWindowPos(self.window, Some(HWND_TOPMOST), a.x, a.y, a.w, a.h, SWP_NOACTIVATE | SWP_SHOWWINDOW)
            };
        }
    }

    /// Puts one window somewhere at once, for the hand that carries it.
    pub fn carry(&mut self, k: Key, to: Rect) {
        if let Some(p) = self.placed.iter_mut().find(|p| p.piece.of == Of::Window(k)) {
            (p.piece.from, p.piece.to) = (to, to);
        }
    }

    fn progress(&self) -> f32 {
        if crate::glide::calm() {
            return 1.0;
        }
        ease(self.start.elapsed().as_secs_f32() * 1000.0 / self.time.max(1.0))
    }

    /// One step. False once everything has arrived.
    pub fn step(&mut self) -> bool {
        let t = self.progress();
        for p in &mut self.placed {
            let a = p.piece.fade.0 + (p.piece.fade.1 - p.piece.fade.0) * t;
            let now = (
                between(p.piece.from, p.piece.to, t).shift(-self.area.x, -self.area.y),
                (a.clamp(0.0, 1.0) * 255.0) as u8,
            );
            if p.last != Some(now) {
                show(p.copy, now.0, now.1, None);
                p.last = Some(now);
            }
        }
        t < 1.0
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
        for p in &self.placed {
            let _ = unsafe { DwmUnregisterThumbnail(p.copy) };
        }
        let _ = unsafe { DestroyWindow(self.window) };
    }
}
