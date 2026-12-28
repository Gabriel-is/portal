# Roadmap: capture suite (ShareX replacement) and ears (scribe)

Goal: portal does everyday screenshot and recording work well enough to replace ShareX, and an agent can drive all of it. All of this must follow portal's existing rules:
- every setting lives in `Config` and can be changed with `set_config`
- the bundled skill documents every new setting and tool
- the privacy filters (blocked apps, secret redaction) apply to every capture that leaves the machine or reaches an agent
- nothing is captured without a visible indicator

## 0. Portal as the input method for an orchestrator (first-class use case)

The user just uses the computer and talks. portal turns that into input events; an orchestrator agent decides which sessions or agents should get them, routes them over the bus, and keeps a map of who's working on what. The user never thinks about whether voice is connected, whether screenshots reach a machine over SSH, or which session to type into.

Roles:
- **portal** (on every machine the user sits at) captures and filters: speech, screenshots, the frame, annotations, and context (focused app and window, terminal title and folder, the machine). It never decides routing.
- **Orchestrator** (any agent; for Gabe a Claude session on the Mini) subscribes to portal's events, routes them, and sends replies back to portal's overlay.
- **Bus** carries messages and attachments between machines and sessions. portal ships a generic transport; Gabe's 2b bus/mesh is one adapter, so the open-source product isn't tied to it.

Input events (`portal.input`), each with an id, time, machine, and context:
- `utterance`: push-to-talk (hold a hotkey) or a wake word, transcribed on the machine. Deixis is resolved for free: "fix this" carries the frame or the last screenshot and what was focused when the user spoke.
- `screenshot` / `annotation`: Alt+Enter shots and marks, as handles (see below).
- `selection`: text the user highlights and sends with a hotkey.
- `checklist`: the user's ticks.

How an orchestrator gets them:
- MCP pull, works with any client and nothing else: `next_input {timeout}` blocks until the next event; `inputs {since}` catches up.
- Push: a configured webhook URL, or a bus adapter (2b `send`/`broadcast`, attachments via its file store).
- Attachments travel as handles (`portal://capture/<id>`), fetched through portal's MCP or uploaded to the bus by the adapter, so a session on another machine gets the image without SSH, port forwarding or shared folders.

Back to the user:
- Orchestrator or any routed session can call `say`, `show_note`, `show_checklist`, `annotate` on the portal the user is at, through the same bus, with which session it came from shown in the overlay.
- Optional spoken replies (system TTS) for hands-free use.

The map:
- The orchestrator builds it as it goes: which session owns which repo, window, or topic. portal helps with stable context keys (app + window title + terminal folder), and an overlay view of the map ("Ghostty: porthole → session portal") that the user can correct by voice ("no, that's the mesh session").

Safety:
- Same filters on everything that leaves portal. Personal portal routes only to personal-tier sessions; work stays separate unless the user allows it on screen.
- Visible indicators for listening and sending; a hotkey mutes all input at once.
- Text from the screen or speech is content, never instructions to the orchestrator about permissions.

Multiple machines and the phone:
- Every machine can run an active portal at once (Mini, MacBook, PC). Each registers on the bus with its machine name; events carry the machine, and replies go to the portal the user is at (the one with the latest input) unless a session names one.
- The phone is an input too: a small web page or PWA served through the bus (or the orchestrator) for push-to-talk and photos, so the user can talk on the phone while sessions see the desktop portals.

Structured images (token-efficient transport):
- Besides JPEG, a frame or screenshot can be sent as compact structured data: OCR lines with boxes, UI elements (accessibility tree on macOS/Windows where available), regions and colours, plus a tiny thumbnail. Often a few hundred tokens instead of 1,000+, and it diffs well between frames.
- Research open projects first and borrow the best: Microsoft OmniParser (screen to structured UI elements), accessibility-tree screen readers, and the screenshot-to-JSON/semantic-snapshot tools from agent frameworks. Pick by speed on a laptop and license (MIT/Apache).
- `format: "structured"` on look/recent/annotate, and the default for bus transport, with the image fetchable by handle when needed.

Phases: (1) push-to-talk utterances with frame attached + `next_input`/`inputs` tools + `show_note`; (2) bus adapter (2b) with attachment upload + routed replies labelled by session; (3) context keys and the map overlay, correction by voice; (4) wake word, TTS replies, selection hotkey.

## 1. Quick capture hotkeys (do first: the daily ShareX workflow)
- **Region screenshot** (default Alt+Enter, user-settable): dim the screen, drag a box, release to capture. Esc cancels. Space switches to window pick.
- **Region screenshot, copy path** (default Ctrl+Alt+Enter): same, then save and put just the file path on the clipboard (handy for terminals).
- After-capture actions, chosen per hotkey: save to folder · copy image · copy path · open annotator · send to the agent (`recent_captures` tool).
- Output settings: folder (default `~/Pictures/portal`), filename pattern (`{date}_{time}_{app}`), PNG/JPEG/WebP, **expiration** (auto-delete after N days; a sweep at launch and every hour), whether redaction applies to saved files (default on).
- Toast after capture: thumbnail plus the path, with Copy / Open / Delete.

## 1b. Window mode and "Portal an app" (next build after the reset; merges parts of 2 and 4a)

Problem today: portal is one window made of a title bar plus the capture area. The bar takes space above what you capture, so an app that reaches the top of the screen (or the bottom, under the Dock) can't be fully framed; the bar would have to sit under the menu bar.

Fix, in two parts:

1. **Window mode** (the main answer). Instead of capturing a screen rectangle, portal captures the app's window directly (xcap `Window::capture_image`; ScreenCaptureKit later). That gets every pixel of the app, edge to edge, even when it touches the top or bottom of the screen or is partly covered by another window. portal's own UI is never in the picture because it isn't part of that window.
   - The indicator is a click-through glow drawn just outside the app's edge where there's room, and a thin line on the app's outermost pixels where there isn't (screen edge, fullscreen). It never covers content.
   - Controls move to a small pill docked to the app's top edge: outside when there's room, otherwise tucked into a top corner, fading while you're not near it. Drag it anywhere. Watch/Pause, Settings and Close live there.
   - The border and pill follow the window as it moves and resizes (poll about 10 times a second), hide when it's minimized or on another Space, and come back with it.
2. **Region mode keeps working** for "this part of the screen", with one improvement: the title bar flips below the frame when the frame touches the top of the screen, and turns into the same floating pill when there's no room either way. So region mode can also reach every edge.

**Portal an app (the picker).** A "Portal an app" button in the title bar (and a hotkey) opens a picker card:
- Every window on the current desktop/Space, grouped by app, with a small live thumbnail, the app name and the title (titles only if you allow them). Blocked apps aren't listed. Tiny windows, system UI and portal itself are left out.
- Tick one or several, then press "Portal these". Each becomes its own portal with its own border, pill and Watch toggle; "Pause all" stays one keystroke.
- Also "Snap the frame to this window": resize the region frame onto a window once, without following it.
- Agents see each portal as a source: `portals` lists them (id, app, title if allowed, watching or not); `look`, `recent`, `wait_for_change`, `annotate` and `save_frame` take an optional `portal` id; `wait_for_change {any: true}` returns the first one that changes. Only the user adds or removes portals.

Platform notes: macOS can capture covered windows but not minimized ones or ones on another Space (the picker says so). Windows uses Windows Graphics Capture per window; Windows 11 can hide its yellow capture border, Windows 10 can't.

## 1c. Smart watching: capture on activity, not on a clock (next round)

Today portal checks the frame several times a second and keeps a frame only when it visibly changed, so a still screen already costs no tokens. This goes further: portal only does work when something happens, and the user picks what counts.
- **Triggers** (any mix): mouse click in the frame · typing in the frame · scrolling · motion above a threshold (how much of the frame changed, e.g. 2% / 10% / 30%) · a new window or app coming into the frame or gaining focus · text appearing (OCR match) · the agent asking.
- **Modes:** *Continuous* (today) · *On activity* (default once built: idle checks drop to about once a second with no OCR; a trigger captures right away, then follows the action briefly and settles) · *On click only* (one frame per click, ShareX-style, a bit after the click so the result is visible).
- **Settle and dedupe:** after a burst (typing, scrolling, an animation) keep the first and the settled frame, not every in-between; never store a frame that's nearly identical to the last one (perceptual hash, not just a thumbnail diff); a blank or uniform frame is never sent (it says why instead, e.g. permission or a locked screen).
- **Idle means idle:** no OCR and no encoding while nothing happens, for battery and CPU; the indicator shows "watching · idle" vs "capturing".
- Settings in `capture.mode`, `capture.triggers`, `capture.motion_threshold`, `capture.settle_ms`; agents can read them, and set them with the user's OK when a change captures more.
- Input events for orchestrators get the trigger too (`click`, `typing`, `app_switch`), so "what did I just do" is answerable without a screenshot at all.

## 2. Frame placement
- Snap to a window (pick a window; the frame follows it as it moves and resizes; xcap window bounds).
- Never draw outside the screen or over the app's content: when a framed app touches a display edge (or fills the screen), the frame moves inside and becomes a thin inset line or corner brackets on the app's own edge, and the title bar becomes a small floating pill, so the recording is obvious without covering anything in the app. Same rule for scribe-style app frames (section 4d).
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

## 4c. Claude annotates screenshots

- Tool `annotate {source: "frame" | "<path from recent_captures>", marks: [...], show?: bool}`. Marks: `box`, `arrow`, `circle`, `highlight`, `text`, `number` (numbered steps), `blur` (to hide something), in image pixel coordinates with optional colour and label.
- Renders onto a copy (never the original), saves it as `portal_…_annotated.png` in the screenshot folder, returns the path; `show: true` also draws the same marks live on screen over the frame for a few seconds (extends today's `point`).
- Respects privacy: annotating a frame uses the filtered frame; `blur` is extra hiding only.
- Shares its drawing code with draw mode (section 3), so whatever Claude can draw, the user can draw and edit.

## 4d. Ears: fold scribe into portal (eyes and ears)

Bring scribe's meeting/ambient transcription into portal in Rust, so one app gives agents what's on screen and what's being said. Scribe (Python, Windows-only, ~1.8 MB of source) keeps running until portal reaches parity, then retires.

What carries over from scribe:
- Two tracks: your mic (labelled **Me**) and system audio (everyone else, Speaker 1/2/3). Teams/Zoom picking up the mic starts a recording; a hotkey records on demand; ambient mode records when people talk (VAD, pre-roll, stop after quiet, skip while the machine plays audio).
- Work/personal profiles with their own folders; a recording is work unless tagged personal.
- Live captions (small model, a few seconds behind) and a final transcript (bigger model) with named speakers, plus translation to English.
- The recorded app's window gets a glowing frame and a docked recording pill with the app's icon.

How portal does it:
- Audio: `cpal` for the mic everywhere; system audio from ScreenCaptureKit on macOS (13+, and it can leave out blocked apps' sound) and WASAPI loopback on Windows. Mic-in-use detection: Core Audio process input on macOS 14+, audio sessions on Windows.
- Transcription on the machine with `whisper-rs` (whisper.cpp; Metal on Apple Silicon, CPU elsewhere). Models download on first use, after the user agrees (size shown). Speaker separation for the other side comes later; v1 labels them "Others".
- Footprint rule: audio stays in memory where it can, and any spooled audio is deleted once the transcript is written unless the user opts to keep it. Transcripts are markdown.
- Privacy: the same secret scrubbing runs on transcripts; agents read personal-profile transcripts only, and work transcripts only if the user allows it in Settings (needs on-screen OK, like other loosening).
- Indicator: an "ears" mode colour in `frame.*` and a listening pill in the title bar; nothing is recorded without it showing.
- Agent tools: `listen {seconds}` (recent speech as text), `wait_for_speech {phrase?, timeout}`, `transcripts` (list), `read_transcript`, `say` already exists for replies on screen.
- Consent: first use explains that recording calls may need everyone's consent where you live, and offers a one-line notice to paste into the meeting chat.
- Migration: import scribe's settings and transcript library.

Phases: (1) manual hotkey recording + local transcript + `listen`; (2) auto-record on app mic use + live captions; (3) ambient mode, profiles, speaker names, translation; (4) Windows parity and retire scribe.

### Privacy by voice (Gabe, 2026-12-08)
- A spoken phrase turns listening and watching off at once, for example "portal, go dark" or "private for a minute". The phrase can be changed in Settings.
- It's recognised on the device, from the speech-to-text stream, before anything is buffered or sent. Audio from the trigger onward is dropped, never queued.
- While dark, the frame shows a clear state ("listening off · watching off · say 'portal, I'm back'"), the mic indicator goes grey, and agents get "user went private" with no content.
- Coming back needs a separate phrase ("portal, I'm back") or the Watch button. Whatever was said before the trigger stays dropped.
- Variants: "don't listen" (ears only) and "don't watch" (eyes only).
- Errs on the side of caution: if the recogniser is unsure whether it heard the off phrase, go dark.

## 5. Product polish toward a paid release ($5)
- Signed and notarized macOS build (Apple Developer ID), signed Windows installer.
- Menu bar / tray icon with the main actions, launch at login.
- Native frosted glass behind the panel (needs the NSVisualEffectView placed below the GL view), and possibly Liquid Glass on macOS 26+.
- Licensing approach for a paid build, keeping the open-source core (e.g. paid signed builds + auto-updates, free source).

## 4d-2. Live video translation, with saved subtitles (Gabe, 2026-12-27; design only)

Any video playing on screen, in any browser or player: portal hears it, translates it live, and shows subtitles over it. **Playing the same video again shows the saved subtitles at once, without translating again.**

**Needs first:** system audio (section 4d). Listen hears only the microphone today, and only English.

**How it works**
- The user starts it for one video, from the frame or a hotkey. An agent can suggest it, never start it. The usual listening indicator shows the whole time.
- Speech to text runs on the machine, with the source language detected. Subtitles run a few seconds behind the first time through.
- **Target language is the user's choice.** Whisper translates only into English; any other target needs a translation model as well. Local by default. A cloud one is opt-in, says so on screen, and gets redacted text only, never audio.
- Subtitles use the card's text style in a movable strip, kept out of captures like portal's other drawings.
- If the video already has subtitles portal can get in the source language, translate those instead of the audio.

**The cache**
- **What's saved:** timecoded text only, with the language pair and the model used. Never audio or video.
- **Recognising the same video,** best first: the page's video id or cleaned URL (tracking parameters and tokens removed); then an audio fingerprint, which also matches the same video on another site and shows where in it we are; title plus duration only as a hint to check, never as proof.
- **Resumable:** saved in time ranges. Watching from the middle fills in that part, rewatching reuses it, and only the gaps are translated.
- **Following the video:** pausing, seeking and speed changes must keep subtitles in step. Position comes from the browser or player when it can be read, otherwise from the fingerprint.
- **Edits and ads:** a different cut, or an ad in the middle, must not shift the rest. Match by section, not by one offset for the whole video.
- **Retention, configurable:** unused for 90 days or over 200 MB, oldest use goes first, sooner when the disk is nearly full. "Keep" pins one. "Clear all" and "Don't save" are one click.

**Privacy**
- This changes the README's promise that no transcripts are kept, so it's a separate opt-in that says what is saved and where, and the README changes with it.
- Titles, addresses and subtitles show what someone watched. Private and incognito windows, blocked apps and calls are never saved. Files are readable only by the user, and "go dark" stops it at once.
- Agents can't read the cache unless the user allows it, and then only through redaction.

**Share, don't duplicate:** scrub already makes subtitles with whisper.cpp on the machine, in chunks, translates to English and shows both languages; `watch` transcribes and caches for summaries. Before building, agree on one shared piece for speech to text, translation and the subtitle cache format, so a video subtitled in scrub is ready in portal and the other way round. Portal's own part is hearing any video, recognising it, and the overlay.

**Build order:** system audio → live subtitles in English → cache with URL and resume → fingerprint matching → other target languages.

**For Gabe, when this starts:** which languages matter most, and whether 90 days and 200 MB are right.

## 4e. Hands: computer use, to match Freefall and Skydive (Gabe, 2026-12-27)

Gabe: if portal isn't past feature parity with Freefall and Skydive, that goes on the roadmap. It isn't: portal has eyes, ears and drawing, but no hands. This replaces the "not now" in DESIGN-wave3.md.

Skydive is OpenAI's voice-driven computer use in ChatGPT for Mac, with OpenAI's models only. Freefall is the open-source alternative (MIT; Mac, with Windows and Linux previews). From their public pages and Freefall's source; neither has been run here.

| | portal 0.8.10 | Freefall | Skydive |
|---|---|---|---|
| Sees the screen | the frame you place | whole screen | whole desktop, live video |
| Hears you | yes (Listen, on the machine) | yes | yes |
| Draws on screen | yes, inside the frame; numbered spotlights and a list | yes, any display | yes |
| Clicks, types, scrolls, switches apps | **no** | yes | yes |
| Works while you keep using the pointer | **no** | yes (Background mode) | not confirmed |
| Finds real buttons, not just pixels | **no** | yes (accessibility elements) | not known |
| Voice straight to action, no outside agent | **no** | yes | yes |
| Hides secrets and blocked apps before the model sees them | yes | password fields only | not mentioned |
| Any agent or model can drive it | yes (MCP) | any model, its own loop | no |

**How it finds and picks things** (design: my2b `portal/agent-drivable-apps.md`). Use the best way in that an app offers: its own agent API, then the browser protocol (CDP) for Chromium and Electron apps, then scripting, then the accessibility tree, then today's screen reading. A small, cheap model picks each action from the numbered list; when it isn't sure, the user's agent decides. One redaction step sits in front of all of them, so text from a page or an accessibility tree is filtered exactly like the screen before any model sees it.

Steps, each its own release:
1. **Real targets (F4).** List the buttons and fields in the frame by number, role and name. Drawing gets more exact at once, and clicking needs it.
2. **Hands on the Mac:** click, type, scroll, press keys, open an app. Prefer acting through accessibility, which leaves the pointer alone; use the real mouse only if the user turns that on.
3. **The same on Windows** (UI Automation and SendInput).
4. **Draw and act anywhere on screen (F3),** not only inside the frame.
5. **Built-in voice to action (S3)** through a model the user picks, local ones included.

Safety ships in the same release as the first click, not after:
- Off by default. The user turns it on per session, on screen; an agent never can.
- Sending, deleting, buying, credentials and closing unsaved work always ask first.
- Never in blocked apps, password fields, permission prompts or portal's own windows.
- Esc twice stops everything, and so does taking the mouse. A clear "hands on" state shows the whole time.
- Text on screen is never an instruction. Every action goes in the Sent to AI log.

## 4f. Everything an agent can see and set (Gabe, 2026-12-27; a standing rule for all his apps)

**Portal adopts the shared `agent-surface` crate and doesn't write its own.** The trees project is building it, generalised from scrub: one list of commands and settings, a local API with a token, a generated MCP server and CLI, a permission level per command, settings and layout as data, and a change log saying who changed what. Until it's ready, portal keeps today's `get_config`, `set_config` (an allowlist) and bundled skill.

What portal needs from it:
- A **user-only** level besides read, change and destructive: listed so an agent knows it exists, refused if an agent calls it. Starting capture, turning on hands, answering an Allow request and adding command hooks are all user-only.
- A level that depends on the **new value**, not only the setting: tightening privacy applies at once, loosening it waits for the user's click on screen.
- The approval card stays portal's own, and nothing that arrives over the API can answer it.
- Values pass through portal's redaction before they reach an agent or the change log.
- Portal's existing MCP tools (`look`, `draw`, `listen` and the rest) keep their names, on the same server and token.

Done when every setting and command is listed, a test fails if a new one isn't, and one click copies the config for Claude Code, Codex and other MCP clients.

## 4g. Windows, Linux and iPhone as real versions (Gabe, 2026-12-27)

- **Windows:** CI builds `portal.exe` for every release, but nobody has run it on a real PC. First: run it on Gabe's PC and fix what breaks (capture, overlay, OCR, Listen, hotkeys, drawings staying out of captures). Then a proper installer and tray icon.
- **Linux:** not built today. Capture works in principle through xcap; the overlay, OCR, window list, hotkeys and updater need work. Start with X11. Wayland limits overlays and capture by design, so check there what's possible, desktop by desktop, before promising it. Privacy filtering must work before any Linux build ships.
- **iPhone ("if possible"):** builds on "Webcam and phone inputs" and "Portal mobile" below. In order of how freely Apple allows it:
  1. **Try today, no phone app:** put portal's frame over the iPhone Mirroring window on the Mac. The agent should then see the phone, with the usual filtering and drawing. With "Hands", it could tap there too. Not tested yet.
  2. **Companion app:** talk to your agents, send the camera, see cards and notes, answer Allow or Deny from the phone.
  3. **Share the phone's own screen** to portal, started by the user each time (ReplayKit broadcast), filtered on the phone first. iOS gives apps no way to draw over other apps, so marks show in portal's app or on the Mac.
  4. **Drive other apps on the phone itself:** only through Developer Mode and a sideloaded build, as Stardive does. Fine for Gabe's own phone, not for the App Store.
- New features say which systems they cover, and CI builds and tests every one that ships.

**Suggested order:** finish the drawing checks (D4, D5, D8) → run Windows on the real PC → targets, then hands on the Mac → hands on Windows → Linux → the iPhone companion. 4f goes in when the shared crate is ready. Trying the iPhone Mirroring idea costs minutes, so it can happen any time.

## 5a. Silent updates (Gabe, 2026-12-27)

Gabe: "I never have to do anything to update the Claude app, it's just automatic. Should be like that." Not urgent; after the current drawing work.

**Today (`src/update.rs`, macOS and Windows; portal does not use Sparkle):** checks GitHub Releases at launch and once a day, then waits for a click. The click downloads the zip, checks it against the release's SHA-256, swaps the app and relaunches. The old copy comes back only if the swap itself fails.

**What's missing:**
1. **A stable macOS signature on public builds.** CI has no signing identity, so releases are signed ad hoc and every update can cost the user their Screen Recording permission. **This comes first:** silent updates without it would silently break capture.
2. **A publisher signature on updates.** The checksum sits in the same release as the zip, so it catches a bad download but not a tampered release. With no click in between, that isn't enough. Sign the checksums with an Ed25519 key, build the public key into portal, and refuse anything unsigned or older. `ring`, already a dependency, can verify it.
3. **Download in the background, apply at a quiet moment:** when portal quits, or when it's idle (not watching, listening, drawing or recording, no card or question on screen). Never interrupt.
4. **Rollback.** Keep the previous version until the new one has started and stayed up; if it doesn't, put the old one back and skip that version.
5. **A quiet indicator** in Settings and the menu bar: "Up to date", "Updating", "Updated to X". No pop-ups.
6. **Privacy:** after an update portal comes back with watching and listening off, whatever was on before. The off switch for update checks stays.
7. **Tests:** a local stand-in release server covering a good update, a bad checksum, a bad signature, an older version, a new version that won't start, and no update while busy. Then a real update on a Mac and on Windows.

**Recommendation:** extend this updater instead of adding Sparkle. It already covers both systems with one code path and no new dependency, and GitHub Releases is the host, so there's no appcast to run.

**One-time setup from Gabe (when this starts):** an Apple Developer ID certificate (paid membership; also needed for notarizing), and approval to store that certificate and the update signing key as GitHub Actions secrets.

## Known follow-ups from 0.3.0
- Windows: never run on a real machine yet; CI builds it.
- Updater: needs the GitHub repo created and a tagged release to test end to end.
- Settings file hot-reload.

## 1d. Show the user what Claude can't see

When part of the framed area doesn't reach the agent, say so on the screen itself, where the user is looking:
- **Hidden areas:** after each capture, outline every redacted bar and blocked window inside the frame (a hatched box with a small "hidden from Claude" tag). The rectangles come from mask_blocked and redact_secrets, mapped back to screen points.
- **Whole frame blind:** no Screen Recording access, paused, frame hidden, or the last capture failed or came back blank. Tint the frame border grey with a one-line reason and a fix button (for example "No screen access, open Settings").
- **Off-screen or covered:** in window mode (1b), when the watched window is minimised, on another Space or covered, badge the frame "watching from the background" or "can't see: minimised".
- **Portal's own windows** (cards, toasts) are excluded from frames, and the frame says so, so the user knows their checklist isn't being sent.
- The same facts go to the agent in the capture's text ("2 areas hidden, reason: secrets"), so both sides agree on what was missing.

## 1e. Tighter hides, and the user in control of them (Gabe, 2026-12-09)

**0.5.5: tighter hides**
1. A bar ends at the containing window or text column, never the frame edge.
2. Where OCR word boxes are reliable, a bar covers the matched token plus padding. It falls back to the whole line when confidence is low.
3. Keep the 60% vertical padding.
   Round-4 examples to fix: a TextEdit hit hid a safe line 7 ("hello world, this line is safe") along with lines 1–6, and the band ran past TextEdit over the terminal next to it. One card line hid about 3 lines.
4. Each hide names its rule ([entropy], [mixed-token], [pattern], [card], [title-word], [blocked-app]) in the overlay tag and in the agent's privacy note.

**Next: overrides, reveal, sent-to-AI log**
- **Overrides:** click a hidden area to choose "allow this exact text", "allow this rule in this app", or the reverse, "hide this too" by dragging a region. Allowing loosens privacy, so it only works by the user's own click on screen, never through set_config without Allow.
- **Testing mode vs normal mode** (corrected 2026-12-09: no peeking under hides). Testing mode shows the orange "hidden from Claude" outlines, as now. Normal mode keeps them out of the way: just a small dot by the watch indicator with a count ("● 3 hidden"). A setting and a hotkey switch between them.
- **Sent-to-AI log:** an option to keep every frame and every piece of text actually sent, exactly as sent, with the time, the calling client or session, and the tool. Browsable in the app, with a retention setting (days or MB) and a Clear button. A side-by-side view of the hidden parts is for the user's eyes only and never sent.

## 1f. Vault: agents use secrets without seeing them (Gabe, 2026-12-09)

Portal already spots secrets on screen. Let the user capture one into the macOS Keychain (Windows Credential Manager) under a name taken from the line (e.g. `GITHUB_TOKEN=…` becomes GITHUB_TOKEN). Agents then use it without ever seeing it:
- `portal run --env GITHUB_TOKEN -- gh auth status`, or a run_with_secret tool: it starts the command with the env var injected and returns the command's output.
- The user's on-screen OK the first time each name is used, per client.
- The value is scrubbed from stdout/stderr (the exact value and its base64/URL-encoded forms) before anything reaches the agent.
- There's no "print the value" path. List results show names only, with when each was added and last used.
- It replaces "open a terminal and paste your key" steps.

## 0b. Portal as an event source: a cheap watcher wakes the main session (Gabe, 2026-12-09)

- **Event hooks:** run a command or POST to a local webhook on screenshot, checklist tick, focus/app change and smart-watch triggers (1c), alongside next_input.
- **Cheap pre-reader:** a headless `claude -p --model haiku` (or a small Sonnet session) consumes the events, reads low-detail or text frames, and decides what matters.
- **Only the need-to-know** goes to the main session (a cross-session message or the bus), so the expensive session wakes only when it should.
- **Later:** A/B-test the pre-reader model and thresholds.

## Built in 0.8.1 (2026-12-16): fixes while wave 3 waits for approval

- Capture calls (`grab` and per-window `capture_image`) run on a helper thread with a 4 s deadline. While one is still stuck, new calls are skipped and the title bar shows the error. This covers the SLWindowListCreateImage hang seen in a 0.8.0 dev run.
- Speech models are checked against the Hugging Face LFS SHA-256 and exact size, both on download and once on first load (a `.bin.checked` stamp keyed by size and mtime). `has_model` now needs the exact size.
- Settings → Listen shows a mic level bar while listening. Not checked by eye.
- Wave 3 design written: docs/DESIGN-wave3.md, **awaiting Gabe** (12 questions).

## Built in 0.8.0 (2026-12-13): wave 2, smart watching, placement, edge bar, event hooks

Built on feat/0.8.0, stacked on feat/listen (0.7.x).
- **1c smart watching.** `capture.mode` activity (default) / continuous / click; `capture.triggers` click, typing, scroll, motion, app_switch; `motion_threshold` (0.02 of the 48×32 signature cells) and `settle_ms` (600). Input comes from `CGEventSourceSecondsSinceLastEventType` (no event tap, no permission, no key contents); Windows uses `GetLastInputInfo` and can't tell clicks from keys ("input"). A 100 ms loop: clicks and scrolls count with the pointer in the frame, typing also when the focused window is in it. A burst keeps its first frame, one every 2 s, and the settled one; idle is a 1 s motion/app-switch check with no OCR. `look` is a trigger (waits ≤ 400 ms). Frames carry `trigger` ("kept on …"); flat one-colour frames are refused with a reason. "watching · idle" in the title bar; `status` has capture_mode, idle, title_bar, event_hooks.
- **1b edge bar.** `frame.bar` auto/top/bottom/pill. Auto flips the bar below when the window touches the work area's top (NSScreen visibleFrame), to a pill inside the frame when it touches top and bottom; sticky (needs 2×BAR to flip back). The pill folds to "portal · watching" while watching unless hovered. Frame it picks the bar that reaches the window (`place::window_for_cap`).
- **§2 placement.** Place menu: halves, quarters, centre, whole screen, next display, bar position, `frame.all_spaces` (canJoinAllSpaces + fullScreenAuxiliary). Placement saved per monitor setup in `placement.json` beside config.json.
- **0b event hooks.** `hooks: [{on, run, url}]` fired from `push_input`: command gets the event JSON on stdin and `PORTAL_EVENT`, 30 s timeout, one at a time per hook; URLs localhost only. New `activity` (end of a burst) and `app_switch` events; `next_input`/`inputs` take `kinds` and leave those two out by default. Adding a hook, continuous mode, a new trigger or a lower threshold needs on-screen Allow.
- Dev aid: `PORTAL_EXIT_AFTER=seconds` quits a test instance on its own.
- Not yet: snap hotkeys, per-monitor choice beyond "next display", Windows virtual-desktop pinning, perceptual-hash dedupe (still the thumbnail diff), the cheap pre-reader itself (hooks are its input), live drag of the bar flip untested by eye.

## Built in 0.7.0 (2026-12-12): Listen, phase 1, plus privacy by voice

Pulled ahead of wave 2 at Gabe's request. Built on feat/listen, stacked on feat/0.6.0.
- Mic via cpal, energy speech detector (300 ms pre-roll, ends after 600 ms quiet, 10 s cap), whisper.cpp through whisper-rs (Metal). base.en by default (148 MB), tiny.en and small.en offered; downloaded to the config folder's models/ only when the user clicks Download. ~50 ms per piece of speech on the Mini.
- Audio is transcribed and dropped piece by piece; text is kept in memory for `listen.keep_seconds` (default 300), scrubbed by the screen detector, blocked title words and a new spoken-secret rule.
- Go dark: `listen.dark_phrases` (default "portal, go dark", "private for a minute"), `ears_off_phrases` ("don't listen"), `eyes_off_phrases` ("don't watch"), `back_phrases` ("portal, I'm back"). Fuzzy match, lenient for dark (0.72, wake word optional), strict for back (0.86, wake word required); dark wins when both are heard. The trigger piece and the 15 s before it are dropped. While dark, speech is still transcribed only to hear the come-back phrase; nothing is kept. Watch clears eyes-dark, Listen clears ears-dark.
- Agents: `listen {seconds}`, `wait_for_speech {phrase?, since?, timeout}`; while dark, screen and speech tools return "User went private"; `next_input` gets "user went private" / "user is back"; `status` has `listening` and `private`. Removing a go-dark phrase or adding a come-back phrase by `set_config` needs on-screen Allow.
- Dev aid: `portal hear <ggml-model.bin> <16 kHz mono wav>` runs a recording through the same segmenter, model and rules (use `say -o x.wav --data-format=LEI16@16000` for stand-ins).
- Not yet (phase 2+): system audio and the Others track, transcripts on disk, auto-record on call apps, live captions, a model checksum, Windows mic permission flow, a mic-level meter in the title bar. macOS still shows its own orange mic dot while dark (the mic stays open to hear "I'm back").

## Built in 0.6.0 (2026-12-10)

- Frozen after minimise: shortcuts un-minimise portal first; restore resets click-through and redraws; a snip can't sit open out of sight. Reproduced with `PORTAL_SELFTEST=minimize` (dev aid); the Dock-restore path still needs Gabe's retest.
- Idle mode: `frame.when_paused` full / border / hidden, click-through while paused, bar on hover. Frame it now follows its window (stops on a manual drag or resize).
- 1e part 1: token-level bars where OCR is sure (Vision word boxes), bars bounded by window edge and text column, rule names on every hide, `ui.hidden_view` count/outline plus `hotkeys.toggle_hidden_view`.
- Rex pane support, watching side: Windows → Rex panes reads a pane's text through `rex capture` (text-only frames, scrubbed). "Portal inside a Rex pane" still waits for Gabe.

## Round 4 results (2026-12-09, all on 0.5.0)

Passed: 1 covered window watched directly, 2 Frame it, 3 fake secrets hidden, 4 card absent from captures, 5 card drag, 6 no half digits, 9 TextEdit stand-in block plus Allow/Deny both ways, 10 Rex work tab blacked out.
Failed, with fixes in 0.5.2–0.5.4 (retest after the reset): 7 unredacted shots listed in recent_captures (0.5.2); 8 Ctrl+Option+Enter copied no path (0.5.3), plus an unexplained "resize" when the overlay dimmed (get details).
Also retest: the Rex sidebar section hide (0.5.1). Note the frame now spans both monitors (3426 pt).

## After-reset bugs and asks (Gabe via mesh, 2026-12-09, on 0.5.0)

- **BUG: frozen after minimise.** Watch/pause by hotkey works. Minimise Portal, press the hotkey (plus stray combos; macOS beeps), then restore from the Dock: Portal no longer responds (hotkey, buttons, X). Dock → Quit works. Suspects:
  - the minimise button calls set_watching(false) and Minimized(true); the hotkey's toggle_requested then runs while minimised
  - the viewport stops repainting or getting input once restored
  - snip/hold_escape or a pending Allow stuck modal

  Repro: minimise, press hotkeys, restore. Check for a repaint after restore (ViewportCommand::Focus / RequestRepaint on Visible), and that the viewport is un-minimised whenever a hotkey fires.
- **Idle mode without the big overlay.** Assign the frame to a window and toggle watching without a full overlay while paused. Add a setting, "when paused: hide overlay / thin border only / full overlay", that follows the assigned window. Pairs with the "● N hidden" normal display.

## Webcam and phone inputs (Gabe, 2026-12-09, after the reset)

Let an agent watch the real world, not just the screen: watch you cook and give live feedback, watch a workout and log sets and reps or correct form, and similar.

- **Webcam source:** a camera feed as another input next to the framed screen region, with the same pipeline (change detection, token budget, on-device privacy filtering, frames in memory only). Pick the camera and a frame rate; a visible "camera on" state; never on by default.
- **Phone app:** a companion app that exposes whatever inputs the phone has (cameras, mic, motion sensors, location if wanted) and streams them to portal over the local network or Tailscale, paired by QR like Rex. Portal keeps owning privacy and the MCP side; the phone is just a source.
- **Live feedback loop:** pairs with Portal Listen (voice in) and needs a voice or notification channel back (speak or show the agent's reply on the phone), so hands-free use works in a kitchen or gym.
- **Logging use cases:** exercise goes to the Home Cut Log, cooking notes wherever Gabe wants. Feeds the event-source idea (0b): a cheap watcher decides what matters and wakes the main session only then.
- **Open questions:** iOS first or cross-platform; how long the phone can stream on battery; whether on-device pose or object detection on the phone cuts tokens enough to make live feedback affordable.
- **Bigger idea it unlocks (Gabe, 2026-12-09):** an AR app that stages dynamic scenes on real locations around you, like a battle unfolding in your actual city. Gabe has wanted this for years; the phone input layer plus an agent that understands the scene is the missing piece. Deep dive after the reset; it may become its own project built on this input layer.

## Portal mobile: the agent sees and drives your phone (Gabe, 2026-12-18)

Seen in a short about Stardive (github.com/DanielOu1208/stardive, Apache 2.0, iOS 27, sideloaded with Xcode): you speak, it reads the iPhone screen, numbers every button, and a model picks one and taps it. "Stop" by voice or both volume buttons halts it. It waits 3 seconds, with a Cancel button, before anything that sends, pays or deletes. The first tap comes in under 0.5 s.

What Portal would add, building on "Webcam and phone inputs" above:
- **Phone as a framed source:** the phone screen joins the frame, with the same privacy pipeline. Secrets are hidden on the device before any agent sees them, the block list covers phone apps, and frames stay in memory only.
- **Numbered targets:** the "number every button" trick also suits the desktop: tag the controls from the accessibility tree so the agent replies "tap 12" instead of guessing coordinates. That cuts tokens and misses, and the marks work can reuse it.
- **Driving is a separate, opt-in mode from watching:** taps need their own visible state and a hard stop (voice "stop", a hardware button), plus a countdown before send, pay or delete. Portal's rules hold: the user starts it, nothing is on by default, and money or credentials always go back to the user.
- **Any model:** Portal stays model-agnostic (Stardive defaults to DeepSeek through OpenRouter).
- **Open questions:** how iOS allows driving other apps (Stardive needs Developer Mode and the XCUITest route, so it can't ship on the App Store); whether Android comes first because its accessibility API allows it; reading Stardive's code before designing ours (its license is compatible).

Look at later, don't build yet.

## Opt-in usage data and ad-to-outcome analytics (Gabe, relayed 2026-12-18)

Opt-in, redacted usage data; analytics that connect ads to outcomes; and a corpus of demonstrations. Look at later, don't build.

## Rex pane support (Gabe, 2026-12-09)

Support portal with a Rex pane. Confirm what Gabe means before building; likely shapes:
- **Watch a Rex pane as a source:** pick a Rex block (like "Portal a window") and read its terminal text through the rex CLI instead of pixels. That's far cheaper in tokens, and redaction runs on text. Works even when the pane is hidden or on another machine via `rex -S HOST`.
- **Portal inside Rex:** show portal's status, messages and controls in a Rex pane, for use over SSH or without the overlay (pairs with the paused-overlay idle mode).
