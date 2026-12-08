# Roadmap: capture suite (ShareX replacement)

Goal: portal does everyday screenshot and recording work well enough to replace ShareX, and an agent can drive all of it. All of this must follow portal's existing rules:
- every setting lives in `Config` and can be changed with `set_config`
- the bundled skill documents every new setting and tool
- the privacy filters (blocked apps, secret redaction) apply to every capture that leaves the machine or reaches an agent
- nothing is captured without a visible indicator

## 1. Quick capture hotkeys (do first: the daily ShareX workflow)
- **Region screenshot** (default Alt+Enter, user-settable): dim the screen, drag a box, release to capture. Esc cancels. Space switches to window pick.
- **Region screenshot, copy path** (default Ctrl+Alt+Enter): same, then save and put just the file path on the clipboard (handy for terminals).
- After-capture actions, chosen per hotkey: save to folder · copy image · copy path · open annotator · send to the agent (`recent_captures` tool).
- Output settings: folder (default `~/Pictures/portal`), filename pattern (`{date}_{time}_{app}`), PNG/JPEG/WebP, **expiration** (auto-delete after N days; a sweep at launch and every hour), whether redaction applies to saved files (default on).
- Toast after capture: thumbnail plus the path, with Copy / Open / Delete.

## 2. Frame placement
- Snap to a window (pick a window; the frame follows it as it moves and resizes; xcap window bounds).
- Snap to a screen quadrant or half, or full screen (buttons and hotkeys).
- Choose which monitor(s) the frame lives on, and which virtual desktops / Spaces it appears on: all, or just this one (macOS `collectionBehavior` canJoinAllSpaces; Windows virtual desktop pinning API).
- Remember the last placement per monitor setup.

## 3. Draw on screen (annotation mode)
- A hotkey enters draw mode over the frame: box, arrow, freehand, highlighter, text, numbered steps, blur/pixelate.
- Annotations are visible to the agent in frames (that's the point: "look at this").
- The same annotator opens on a fresh screenshot before saving or copying.

## 4. Triggered and heavier capture (agent- or user-defined rules)
- **Modes:** screenshot · GIF (N seconds, fps, max width) · video (MP4; ScreenCaptureKit on macOS, Windows Graphics Capture; xcap has a `video_recorder`).
- **Triggers:** on hotkey · when the frame changes · when text appears (OCR match, e.g. "Error") · every N seconds · when an app gains focus · on agent request.
- New tools: `capture_screenshot`, `record_gif`, `record_video`, `add_rule`, `list_rules`, `remove_rule`, `recent_captures`.
- Each mode gets its own indicator style (colour, effect) in `frame.*`, so the user always knows which mode is live (e.g. red glow = watching, solid magenta = recording video).
- Storage caps: maximum folder size, oldest-first cleanup, never record without the indicator.

## 4a. Watch windows you can't see (background monitoring)

- The user picks one or more windows (a picker listing app + title, or "the window under the mouse"). portal captures each window directly, so it works while the window is covered or on another part of the screen. On macOS, ScreenCaptureKit captures covered windows but not minimized ones or windows on another Space; say so in the picker. Windows' Graphics Capture API has similar rules.
- Only the user adds or removes watched windows. Agents can list them and read them, never add one. Blocked apps can't be picked at all.
- Every watched window gets the same pipeline as the frame: secret redaction, change detection, memory-only buffer.
- Indicator: a small "watching N windows" pill in the title bar, plus a tinted border on each watched window while it's visible. Pausing stops all of them.
- Agent tools: `windows` (list watched windows), `look`/`recent`/`wait_for_change` take an optional `window` id; `wait_for_change` with `any: true` returns the first watched window that changes (good for "tell me when the build finishes").

## 4b. Agent overlays: checklists and notes for the user

- New tool `show_checklist {title, steps: [{text, detail?}], mode: "manual" | "auto"}` opens a small floating card (its own always-on-top viewport, glass style, movable, collapsible) next to the frame.
- Manual mode: the user ticks steps; the agent reads progress with `checklist_status` or blocks on `wait_for_checklist` until a step changes.
- Auto mode: the agent ticks steps as it sees them happen (`update_checklist {step, state: "pass" | "fail" | "skip" | "active", note?}`); the user can still tick or untick, and the user's ticks win.
- Step states: pending, active (highlighted), pass, fail (shows the note), skip. A "Copy results" button puts a plain-text report on the clipboard.
- Also `show_note {markdown, seconds?}` for one-off instructions; `clear_overlay`.
- Overlays never cover the capture area and aren't captured.

## 5. Product polish toward a paid release ($5)
- Signed and notarized macOS build (Apple Developer ID), signed Windows installer.
- Menu bar / tray icon with the main actions, launch at login.
- Native frosted glass behind the panel (needs the NSVisualEffectView placed below the GL view), and possibly Liquid Glass on macOS 26+.
- Licensing approach for a paid build, keeping the open-source core (e.g. paid signed builds + auto-updates, free source).

## Known follow-ups from 0.3.0
- Windows: never run on a real machine yet; CI builds it.
- Updater: needs the GitHub repo created and a tagged release to test end to end.
- Settings file hot-reload.
