//! macOS: portal lives in the menu bar, not the Dock.
//!
//! As a regular Dock app, portal's extra windows (the note card, the picker, the snip
//! screen) made the Dock re-lay itself out, so it twitched while an agent drew or showed
//! notes. Now portal runs as an accessory app (LSUIElement in the bundle, and the
//! activation policy set here for a bare binary). Its menu bar item gives you the things
//! the Dock icon used to: show the frame, start or stop watching, Settings and Quit.

use std::sync::atomic::{AtomicBool, Ordering};

/// Asked from the menu, handled by the app on its next frame.
pub static OPEN_SETTINGS: AtomicBool = AtomicBool::new(false);
pub static QUIT: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
mod imp {
    use super::{OPEN_SETTINGS, QUIT};
    use crate::state::Shared;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
    use objc2_foundation::NSString;
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, OnceLock};

    static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

    fn poke(f: impl FnOnce(&Shared)) {
        if let Some(s) = SHARED.get() {
            f(s);
            s.repaint();
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PortalMenuTarget"]
        struct Target;

        impl Target {
            #[unsafe(method(toggleWatch:))]
            fn toggle_watch(&self, _sender: *mut AnyObject) {
                poke(|s| s.toggle_requested.store(true, Ordering::Relaxed));
            }
            #[unsafe(method(toggleFrame:))]
            fn toggle_frame(&self, _sender: *mut AnyObject) {
                poke(|s| s.visible_toggle_requested.store(true, Ordering::Relaxed));
            }
            #[unsafe(method(openSettings:))]
            fn open_settings(&self, _sender: *mut AnyObject) {
                poke(|_| OPEN_SETTINGS.store(true, Ordering::Relaxed));
            }
            #[unsafe(method(quit:))]
            fn quit(&self, _sender: *mut AnyObject) {
                poke(|_| QUIT.store(true, Ordering::Relaxed));
            }
        }
    );

    struct Ui {
        item: Retained<NSStatusItem>,
        watch: Retained<NSMenuItem>,
        frame: Retained<NSMenuItem>,
        _target: Retained<Target>,
        _menu: Retained<NSMenu>,
        shown: Option<(bool, bool)>,
    }

    thread_local! {
        static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    }

    fn entry(mtm: MainThreadMarker, menu: &NSMenu, target: &Target, title: &str, action: objc2::runtime::Sel, key: &str) -> Retained<NSMenuItem> {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key))
        };
        unsafe { item.setTarget(Some(target)) };
        menu.addItem(&item);
        item
    }

    /// Call every frame from the UI thread: sets things up once, then keeps the menu's
    /// wording and the icon in step with watching and the frame being shown.
    pub fn sync(shared: &Arc<Shared>, watching: bool, frame_shown: bool) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let _ = SHARED.set(shared.clone());
        UI.with(|cell| {
            let mut cell = cell.borrow_mut();
            if cell.is_none() {
                let app = NSApplication::sharedApplication(mtm);
                app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
                let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
                let menu = NSMenu::new(mtm);
                let watch = entry(mtm, &menu, &target, "Start watching", sel!(toggleWatch:), "");
                let frame = entry(mtm, &menu, &target, "Hide the frame", sel!(toggleFrame:), "");
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                entry(mtm, &menu, &target, "Settings…", sel!(openSettings:), ",");
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                entry(mtm, &menu, &target, "Quit Portal", sel!(quit:), "q");
                let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
                item.setMenu(Some(&menu));
                *cell = Some(Ui { item, watch, frame, _target: target, _menu: menu, shown: None });
            }
            let ui = cell.as_mut().unwrap();
            if ui.shown == Some((watching, frame_shown)) {
                return;
            }
            ui.shown = Some((watching, frame_shown));
            ui.watch.setTitle(&NSString::from_str(if watching { "Stop watching" } else { "Start watching" }));
            ui.frame.setTitle(&NSString::from_str(if frame_shown { "Hide the frame" } else { "Show the frame" }));
            if let Some(button) = ui.item.button(mtm) {
                let (symbol, tip) = if watching { ("eye.fill", "Portal: watching") } else { ("eye.slash", "Portal: not watching") };
                let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), Some(&NSString::from_str(tip)));
                match image {
                    Some(img) => {
                        img.setTemplate(true);
                        button.setImage(Some(&img));
                        button.setTitle(&NSString::from_str(""));
                    }
                    None => button.setTitle(&NSString::from_str(if watching { "portal ●" } else { "portal" })),
                }
                button.setToolTip(Some(&NSString::from_str(tip)));
            }
        });
    }
}

#[cfg(target_os = "macos")]
pub use imp::sync;

#[cfg(not(target_os = "macos"))]
pub fn sync(_shared: &std::sync::Arc<crate::state::Shared>, _watching: bool, _frame_shown: bool) {}

/// The app's side: take what the menu asked for since last frame.
pub fn take(flag: &AtomicBool) -> bool {
    flag.swap(false, Ordering::Relaxed)
}
