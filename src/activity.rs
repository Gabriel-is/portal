//! What the user is doing, cheaply: seconds since the last click, keystroke or scroll, from
//! the OS's own idle counters. No event tap, no key contents, no extra permission. Used by
//! smart watching to capture when something happens instead of on a clock.

/// Kinds of input seen within the last `window` seconds: "click", "typing", "scroll"
/// (macOS), or "input" for any of them where the OS can't tell them apart (Windows).
pub fn recent(window: f64) -> Vec<&'static str> {
    imp::recent(window)
}

#[cfg(target_os = "macos")]
mod imp {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    /// kCGEventSourceStateCombinedSessionState
    const COMBINED: i32 = 0;
    const LEFT_DOWN: u32 = 1;
    const RIGHT_DOWN: u32 = 3;
    const KEY_DOWN: u32 = 10;
    const SCROLL: u32 = 22;
    const OTHER_DOWN: u32 = 25;

    fn since(t: u32) -> f64 {
        unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED, t) }
    }

    pub fn recent(window: f64) -> Vec<&'static str> {
        let mut out = vec![];
        if [LEFT_DOWN, RIGHT_DOWN, OTHER_DOWN].iter().any(|t| since(*t) < window) {
            out.push("click");
        }
        if since(KEY_DOWN) < window {
            out.push("typing");
        }
        if since(SCROLL) < window {
            out.push("scroll");
        }
        out
    }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    pub fn recent(window: f64) -> Vec<&'static str> {
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let ok = unsafe { GetLastInputInfo(&mut li) }.as_bool();
        let ago = unsafe { GetTickCount() }.wrapping_sub(li.dwTime) as f64 / 1000.0;
        if ok && ago < window { vec!["input"] } else { vec![] }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    pub fn recent(_window: f64) -> Vec<&'static str> {
        vec![]
    }
}
