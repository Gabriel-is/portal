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
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    active: Vec<HotKey>,
    applied: Option<config::Hotkeys>,
    map: Arc<Mutex<HashMap<u32, Action>>>,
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
                None => return,
            }
            s.repaint();
        }));
        Some(Self { manager, active: vec![], applied: None, map, errors: vec![] })
    }

    /// Register the configured shortcuts if they changed. Main thread only.
    pub fn sync(&mut self, want: &config::Hotkeys) {
        if self.applied.as_ref() == Some(want) {
            return;
        }
        for hk in self.active.drain(..) {
            let _ = self.manager.unregister(hk);
        }
        let mut map = self.map.lock().unwrap();
        map.clear();
        self.errors.clear();
        for (spec, action, name) in [
            (&want.toggle_watch, Action::ToggleWatch, "Watch / pause"),
            (&want.toggle_visible, Action::ToggleVisible, "Show / hide"),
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
        self.applied = Some(want.clone());
    }
}
