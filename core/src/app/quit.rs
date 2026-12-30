//! Ending an app from search, also one that only runs in the tray: "quit discord", "restart steam", "kill blender".

use super::*;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

pub(super) const FORCE: &str = "Force quit";

impl App {
    /// The programs of an app that have a window or an icon in the tray. What else runs by that name, such as a server, is not meant.
    pub(super) fn running(&self, n: usize) -> Vec<(u32, Vec<Key>)> {
        let mut out: Vec<(u32, Vec<Key>)> = Vec::new();
        let mut note = |pid: u32, k: Option<Key>| match out.iter_mut().find(|p| p.0 == pid) {
            Some(p) => p.1.extend(k),
            None => out.push((pid, k.into_iter().collect())),
        };
        for (k, w) in self.wm.iter().flat_map(|w| &w.wins) {
            if self.catalog.of(&w.app, w.id.as_deref()) == Some(n) {
                note(wnd::pid(*k), Some(*k));
            }
        }
        for h in tray::windows() {
            if self.catalog.of(&wnd::program(h), None) == Some(n) {
                note(wnd::pid(h), None);
            }
        }
        out
    }

    /// The row for "quit discord", when it runs.
    pub(super) fn quit_row(&self) -> Option<Row> {
        let q = self.field.text.trim().to_lowercase();
        let verbs = [
            ("force quit ", FORCE),
            ("kill ", FORCE),
            ("quit ", "Quit"),
            ("close ", "Quit"),
            ("exit ", "Quit"),
            ("end ", "Quit"),
            ("restart ", "Restart"),
            ("relaunch ", "Restart"),
            ("reopen ", "Restart"),
        ];
        let (rest, how) = verbs.iter().find_map(|(v, how)| Some((q.strip_prefix(v)?.trim(), *how)))?;
        if rest.len() < 2 {
            return None;
        }
        let first = search::rows(rest, &self.catalog, &self.commands, &self.keys.list).into_iter().next()?;
        let Act::App(n) = first.act else { return None };
        // Windows' own shell only has its windows closed.
        let desktop = first.title == "File Explorer";
        if self.running(n).iter().all(|p| p.1.is_empty() && desktop) || desktop && how != "Quit" {
            return None;
        }
        Some(Row {
            title: format!("{how} {}", first.title),
            detail: String::new(),
            section: "Actions",
            face: first.face,
            act: Act::Quit(n, how),
        })
    }

    pub(super) fn quit(&mut self, n: usize, how: &'static str) {
        let name = self.catalog.apps[n].name.clone();
        // The coding agents live in Tern, also when its window is closed.
        let spare = name == "Tern";
        self.end(name, self.running(n), Catalog::target(&self.catalog.apps[n].id), how, spare);
    }

    /// Ends the program behind an icon in the tray.
    pub(super) fn quit_icon(&mut self, icon: &str, how: &'static str) {
        let Some(h) = tray::window(icon) else { return };
        let (pid, program) = (wnd::pid(h), wnd::program(h));
        match self.catalog.of(&program, None) {
            Some(n) if how != FORCE => self.quit(n, how),
            Some(n) => {
                let app = &self.catalog.apps[n];
                self.end(app.name.clone(), self.running(n), Catalog::target(&app.id), how, false);
            }
            None => {
                let own = self.wm.iter().flat_map(|w| w.wins.keys()).copied().filter(|k| wnd::pid(*k) == pid);
                self.end(wnd::app_name(&program), vec![(pid, own.collect())], program, how, false);
            }
        }
    }

    /// `spare` leaves a program running that does not go by itself.
    fn end(&self, name: String, mut all: Vec<(u32, Vec<Key>)>, target: String, how: &'static str, spare: bool) {
        // One without a window is asked by way of its icon in the tray.
        let windows: Vec<Key> = all
            .iter()
            .flat_map(|p| p.1.clone())
            .chain(tray::windows().into_iter().filter(|h| all.iter().any(|p| p.1.is_empty() && p.0 == wnd::pid(*h))))
            .collect();
        // The frame of a Store app belongs to Windows and holds others too.
        all.retain(|p| {
            !wnd::path(p.0).is_some_and(|p| {
                p.to_lowercase().ends_with("applicationframehost.exe") || p.to_lowercase().ends_with(r"\explorer.exe")
            })
        });
        // Those that run as administrator hear nothing from us; ending them takes the user's permission.
        let raised: Vec<(u32, String)> =
            all.iter().filter(|p| wnd::above(p.0)).map(|p| (p.0, wnd::path(p.0).unwrap_or_default())).collect();
        if how != "Quit" && !raised.is_empty() {
            let again = if how == "Restart" { raised[0].1.clone() } else { String::new() };
            return helper::end(again, raised.iter().map(|p| p.0).collect());
        }
        // One that ran as administrator does so again, for which Windows asks.
        let target = match all.iter().find(|p| wnd::deaf(p.0)).and_then(|p| wnd::path(p.0)) {
            Some(path) => format!("admin:{path}"),
            None => target,
        };
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
            if how != FORCE || all.is_empty() {
                windows.iter().for_each(|k| wnd::close(*k));
            }
            let mut left: Vec<_> = all
                .iter()
                .filter_map(|p| unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, p.0) }.ok())
                .collect();
            let denied = left.len() < all.len() && windows.iter().any(|k| wnd::alive(*k));
            let ended = |h: &windows::Win32::Foundation::HANDLE| unsafe { WaitForSingleObject(*h, 0) }.0 == 0;
            let began = Instant::now();
            // One that asks whether to save keeps its window, and is left alone. One that has only gone to the tray is ended,
            // and one whose windows are gone for good gets time to finish what it is writing.
            let mut asks = false;
            while how != FORCE && !left.iter().all(ended) && began.elapsed() < Duration::from_secs(12) {
                std::thread::sleep(Duration::from_millis(100));
                asks = windows.iter().any(|k| wnd::alive(*k) && wnd::visible(*k));
                let hides = windows.iter().any(|k| wnd::alive(*k));
                if !asks && hides && began.elapsed() > Duration::from_secs(2)
                    || asks && began.elapsed() > Duration::from_secs(5)
                {
                    break;
                }
            }
            if !asks && !spare {
                left.iter().filter(|h| !ended(h)).for_each(|h| drop(unsafe { TerminateProcess(*h, 0) }));
            }
            let gone = left.iter().all(|h| unsafe { WaitForSingleObject(*h, 3000) }.0 == 0);
            left.drain(..).for_each(|h| drop(unsafe { CloseHandle(h) }));
            hub::post(hub::Note::Ended);
            if denied {
                crate::notices::say(
                    &format!("{name} runs as administrator"),
                    "Force quit asks Windows for permission to end it.",
                );
            } else if how == "Restart" && (gone || spare) && !asks {
                std::thread::sleep(Duration::from_millis(400));
                helper::open(&target);
            }
        });
    }
}
