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

## 5. Product polish toward a paid release ($5)
- Signed and notarized macOS build (Apple Developer ID), signed Windows installer.
- Menu bar / tray icon with the main actions, launch at login.
- Native frosted glass behind the panel (needs the NSVisualEffectView placed below the GL view), and possibly Liquid Glass on macOS 26+.
- Licensing approach for a paid build, keeping the open-source core (e.g. paid signed builds + auto-updates, free source).

## Known follow-ups from 0.3.0
- Windows: never run on a real machine yet; CI builds it.
- Updater: needs the GitHub repo created and a tagged release to test end to end.
- Settings file hot-reload.
