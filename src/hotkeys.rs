//! Global shortcuts from the settings, re-registered whenever they change.

use crate::config;
use crate::state::Shared;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum Action {
    ToggleWatch,
    ToggleVisible,
    ToggleHiddenView,
    ToggleListen,
    Region,
    RegionPath,
    CancelSnip,
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    active: Vec<HotKey>,
    applied: Option<(config::Hotkeys, String, String)>,
    map: Arc<Mutex<HashMap<u32, Action>>>,
    /// A plain Esc, held only while the screenshot overlay is up.
    escape: Option<HotKey>,
    /// Problems from the last registration, shown in settings.
    pub errors: Vec<String>,
}

impl Hotkeys {
    /// Must run on the main thread.
    pub fn new(shared: &Arc<Shared>) -> Option<Self> {
        let manager = GlobalHotKeyManager::new().map_err(|e| eprintln!("portal: no global hotkeys: {e}")).ok()?;
        let map: Arc<Mutex<HashMap<u32, Action>>> = Arc::default();
        let (m, s) = (map.clone(), shared.clone());
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            if ev.state != HotKeyState::Pressed {
                return;
            }
            match m.lock().unwrap().get(&ev.id).copied() {
                Some(Action::ToggleWatch) => s.toggle_requested.store(true, Ordering::Relaxed),
                Some(Action::ToggleVisible) => s.visible_toggle_requested.store(true, Ordering::Relaxed),
                Some(Action::ToggleHiddenView) => {
                    let mut c = s.cfg();
                    c.ui.hidden_view = if c.ui.hidden_view == "outline" { "count".into() } else { "outline".into() };
                    s.apply_config(c);
                }
                Some(Action::ToggleListen) => s.ears.toggle_requested.store(true, Ordering::Relaxed),
                Some(Action::Region) => *s.snip_requested.lock().unwrap() = Some(false),
                Some(Action::RegionPath) => *s.snip_requested.lock().unwrap() = Some(true),
                Some(Action::CancelSnip) => s.snip_cancel.store(true, Ordering::Relaxed),
                None => return,
            }
            s.repaint();
        }));
        Some(Self { manager, active: vec![], applied: None, map, escape: None, errors: vec![] })
    }

    /// Grab Esc system-wide while the screenshot overlay is up, so it can always be cancelled
    /// even if macOS didn't give the overlay keyboard focus. Main thread only.
    pub fn hold_escape(&mut self, on: bool) {
        match (on, self.escape) {
            (true, None) => {
                let hk = HotKey::new(None, global_hotkey::hotkey::Code::Escape);
                if self.manager.register(hk).is_ok() {
                    self.map.lock().unwrap().insert(hk.id(), Action::CancelSnip);
                    self.escape = Some(hk);
                }
            }
            (false, Some(hk)) => {
                let _ = self.manager.unregister(hk);
                self.map.lock().unwrap().remove(&hk.id());
                self.escape = None;
            }
            _ => {}
        }
    }

    /// Register the configured shortcuts if they changed. Main thread only.
    pub fn sync(&mut self, want: &config::Hotkeys, shots: &config::Shots) {
        let key = (want.clone(), shots.region_hotkey.clone(), shots.region_path_hotkey.clone());
        if self.applied.as_ref() == Some(&key) {
            return;
        }
        for hk in self.active.drain(..) {
            let _ = self.manager.unregister(hk);
        }
        let mut map = self.map.lock().unwrap();
        map.retain(|_, a| matches!(a, Action::CancelSnip));
        self.errors.clear();
        for (spec, action, name) in [
            (&want.toggle_watch, Action::ToggleWatch, "Watch / pause"),
            (&want.toggle_visible, Action::ToggleVisible, "Show / hide"),
            (&want.toggle_hidden_view, Action::ToggleHiddenView, "Outline hidden areas"),
            (&want.toggle_listen, Action::ToggleListen, "Listen on / off"),
            (&shots.region_hotkey, Action::Region, "Region screenshot"),
            (&shots.region_path_hotkey, Action::RegionPath, "Region screenshot, copy path"),
        ] {
            if spec.is_empty() {
                continue;
            }
            match spec.parse::<HotKey>() {
                Ok(hk) => match self.manager.register(hk) {
                    Ok(()) => {
                        map.insert(hk.id(), action);
                        self.active.push(hk);
                    }
                    Err(e) => self.errors.push(format!("{name} ({spec}): {e}; another app may own it")),
                },
                Err(e) => self.errors.push(format!("{name} ({spec}): {e}")),
            }
        }
        for e in &self.errors {
            eprintln!("portal: hotkey {e}");
        }
        self.applied = Some(key);
    }
}

