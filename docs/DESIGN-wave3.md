# Wave 3 design (0.9): sent-to-AI log, hide overrides, draw mode, GIF/video

**Status: awaiting Gabe's approval** (each question now has a recommended answer, below). Nothing here is built yet. Written 2026-12-16 from roadmap sections 1e, 3, 4 and 4c. Answer the questions under each feature (a one-word answer is fine) and say "approved", and the next session builds it in the order below, one small bite at a time, with a version bump and a test round per bite.

## Approve in two minutes

Reply "approved as recommended", or give the numbers you want changed. The evidence for Q1, Q10 and Q12 is in `lab/record-cost/FINDING.md` (branch `lab/record-cost`). The Freefall comparison (annotation, speed, clicking) is in `lab/freefall` (branch `lab/freefall`). The evidence for Q4 and Q8 is in `lab/override-stability` and `lab/draw-order` (branch `lab/wave3`). All of it ran on stand-in frames.

| Q | Recommendation | Why |
|---|---|---|
| Q1 | Off by default, keep 3 days or 200 MB | A frame is 28–110 KB as JPEG, so 200 MB holds about 2,000–7,000 frames, which is many hours at smart-watching rates |
| Q2 | Skip the unredacted side-by-side view | Nothing unredacted ever touches disk. The log draws outlines where things were hidden instead |
| Q3 | Log speech text too | Same choke point. The text is already scrubbed |
| Q4 | Hash the **normalised** text (letters and digits only, lowercased), salted per install | Lab (`lab/override-stability`): OCR reads the same fake secret differently from frame to frame. An exact match failed in 0 of 24 reads for 2 of 5 lines, while normalised text matched every read for 3 of 5. A miss fails safe (it stays hidden). Plain text would be a list of near-secrets on disk |
| Q5 | Card numbers and blocked apps can never be allowed. Private keys can't either | They're the worst leaks, and a click by mistake shouldn't undo them |
| Q6 | Overrides only work in testing mode | A stray click in normal mode can't reveal anything |
| Q7 | Ctrl+Option+Cmd+D (Windows: Ctrl+Alt+Shift+D) | Matches the other hotkeys and is free |
| Q8 | Marks stay until cleared, and the agent is told how many. **Marks are drawn after the privacy filter** | "Look at this" only works if the marks persist. Lab (`lab/draw-order`): an arrow through fake secret lines stopped 2 of 5 being detected while they were still readable, so marks must never be in the image OCR reads |
| Q9 | Yes: agent marks in a different colour, and you can delete them | It reuses `annotate show:true` |
| Q10 | Yes, filtered frames, at whatever rate the filter manages | The lab shows the filter is the limit, not the encoder: 32 ms per 1280×800 frame (15–30 fps), but 377 ms per Retina full screen (2–3 fps). Only frames that change get OCR, so still screens record smoothly. Shrinking frames before OCR to go faster hid fewer secrets (4 lines instead of 6), so it's ruled out. Encode with the OS (VideoToolbox, Media Foundation): it takes 0.3–0.7 s for 10 s of frames and needs no bundled encoder |
| Q11 | Only your hotkey and rules you've approved. An agent can ask, and you click to start | Recording is the most exposing thing portal does |
| Q12 | 1 GB cap, plus a "recordings use X MB" line in Settings | 10 s of filtered H.264 is 27–46 KB and a GIF is about 74 KB, so 1 GB is plenty |

Rules that apply to all four:
- Anything that shows Claude more needs the user's own click on screen, or Allow when an agent asks through set_config. That's the same rule as today.
- Nothing new leaves the Mac. Files go under the portal config folder or the screenshot folder, each with its own cap.
- Every recording state has its own visible indicator. Nothing records without one.

## Build order (recommended)

1. **Sent-to-AI log.** It's the smallest, it makes the other three easier to check, and it's pure transparency: it only records what already went out.
2. **Hide overrides.** This is the feature most asked for after round 4, and the log lets you check the result.
3. **Draw mode.** It reuses the marks code in `src/annotate.rs` that agents already use.
4. **GIF and video.** This is the biggest bite: new capture paths (ScreenCaptureKit), an encoder, storage caps and a new indicator style.

## 1. Sent-to-AI log

**What it does.** When it's on, portal keeps a copy of every tool result it sends to an agent, exactly as sent: the image bytes, the text, the time, the tool, and the client name from MCP `initialize` (e.g. "claude-code"). Settings gets a **Sent to AI** tab that lists entries newest first. Clicking one shows the image and text that were sent. A **Clear** button wipes everything.

**Where it hooks in.** There's one choke point: the `tools/call` response in `mcp::handle_body`. Only results go in the log. Errors and "User went private" replies are logged as one line with no content.

**Storage.** Files go in `config dir/sent/` as one JSON line per call plus JPEGs. The retention setting is `log.keep_days` (default 3) and `log.max_mb` (default 200), and the oldest files are dropped first by the same hourly sweep that clears old screenshots.

**Privacy.** The log holds only what was already sent, so it adds no new exposure for Claude. It does put a copy on disk, though, so it's **off by default**, and an agent can't turn it on without Allow. Going dark doesn't delete it, because it's what was sent before you went dark.

**The "what was hidden" view.** The roadmap asks for a side-by-side view of the hidden parts, for your eyes only. That needs the unredacted original, which portal never keeps today. **Proposal:** skip it in this wave. The log shows what Claude saw, with the hidden-area outlines drawn on that same image. Nothing unredacted is ever stored.

**Questions for Gabe**
- Q1. Off by default, 3 days or 200 MB, OK?
- Q2. OK to skip the unredacted side-by-side view, so nothing unredacted ever touches disk?
- Q3. Log speech text too (`listen` and `wait_for_speech` results)? Proposal: yes, because it's the same choke point.

## 2. Hide overrides

**What it does.** In testing mode (Ctrl+Option+Cmd+O, where outlines show), clicking a hidden area opens a small menu. It names the rule that hid the area and offers:
- **Allow this exact text:** that string is never hidden again, in any app. It's stored as a SHA-256 hash of the text, never the text itself.
- **Allow this rule in this app:** e.g. no entropy hides in Xcode.
- **Cancel.**

**Hide this too.** Shift-drag a box over the frame to always black out that region of that app's window. The box is stored relative to the window, so it moves with the window.

Overrides are listed in Settings → Privacy, each with a Remove button.

**Rules**
- Allowing only works by a real click on screen. `set_config` changes that add an allow need Allow, the same as other loosening changes. Removing an allow or adding a "hide this too" box is tightening, so it goes through with no prompt.
- Blocked apps and the card-number rule can't be allowed at all. Those stay hidden.
- An allowed area is still counted, so the agent sees "1 area allowed by the user" in its privacy note. That keeps both sides honest.

**Questions for Gabe**
- Q4. Should "allow this exact text" store a hash, as proposed, rather than the plain text? The catch is that a hash can't be shown in the Settings list, so the list would say "allowed text from Terminal, 12 Dec" instead.
- Q5. Should card numbers stay never-allowable? Anything else that should be?
- Q6. Should overrides only work in testing mode? Proposal: yes, so a stray click in normal mode can't reveal anything.

## 3. Draw mode

**What it does.** A hotkey (proposal: Ctrl+Option+Cmd+D) freezes nothing and covers nothing extra. It turns the frame's inside into a canvas with a small toolbar: box, arrow, freehand, highlighter, text, numbered step, blur, undo, clear, done. Marks stay on screen until you press Clear or Esc, and they're in the frames the agent sees ("look at this"). That's the point of the feature.

**How it's built**
- Marks use the same `annotate::Mark` type and renderer that agents use. The overlay draws them live. Capture runs the privacy filter on the unmarked frame first, then burns the marks into the filtered copy. Marks drawn first can break OCR of a secret under them (see `lab/draw-order`), so they never touch what gets hidden.
- Blur is an extra hide. It's applied after the privacy filter too, so it can only remove information, never add it.
- While draw mode is on, clicks go to the canvas, not the app underneath, and the frame border shows a different style so you know.
- The same toolbar opens on a fresh screenshot (Snip, then Draw) before it's saved or copied.

**Questions for Gabe**
- Q7. Is Ctrl+Option+Cmd+D OK for the hotkey?
- Q8. Should marks clear themselves after a while (proposal: no, they stay until you clear them), and should the agent be told "the user drew 3 marks"? Proposal: yes.
- Q9. Should the agent be able to add marks to your live drawing (`annotate show:true` already draws boxes for a few seconds)? Proposal: yes, in a different colour, and you can delete them.

## 4. GIF and video, with rules

**Modes.** GIF (N seconds, fps, max width) and MP4 video. On macOS this uses ScreenCaptureKit through objc2. On Windows it uses Windows Graphics Capture, which is planned but only cross-checked until there's a PC run.

**Triggers (rules).** On hotkey, on agent request (with the user's OK the first time each session), every N seconds, when OCR text appears (e.g. "Error"), and when an app gains focus. The tools are `record_gif`, `record_video`, `add_rule`, `list_rules`, `remove_rule` and `recent_captures`. A rule that records without a hotkey is loosening, so it needs Allow.

**Privacy.** Every frame goes through the same filter as the live frame, so hides are burned in. A GIF is built from filtered frames only. Video is the hard part: a native ScreenCaptureKit stream is not filtered. **Proposal:** in the first version, video is also built from filtered frames, at 5–10 fps, and encoded with a pure-Rust or bundled encoder. True native-rate video, with redaction per frame, comes later.

**Indicator.** Recording shows a solid magenta border and "● REC 0:12" in the title bar. Going dark stops any recording at once and deletes the partial file.

**Storage.** Recordings go in the screenshot folder under `recordings/`, capped by `record.max_mb` (default 1 GB, oldest first) and the existing `shots.expire_days`.

**Questions for Gabe**
- Q10. Is "video = filtered frames at 5–10 fps" OK for now, given it's privacy-safe but not smooth?
- Q11. Should an agent be able to start a recording at all, or only rules you've approved and your own hotkey?
- Q12. Is a 1 GB cap OK, with the Mini short on disk? Proposal: 1 GB, plus a "recordings use X MB" line in Settings.

## Cross-cutting requirements

**Any model, any agent (Gabe, 2026-12-17: a baseline for everything, not a feature).**
- **Any agent can drive portal.** It already speaks MCP over HTTP and `portal stdio`, so Claude Code, Codex and any MCP client or local-model app work today. Keep every new feature (draw mode, the log, overrides, recording) reachable through MCP tools, never through one vendor's API.
- **The model sits behind an interface.** Today portal calls no model: the agent brings its own, and Listen uses local whisper. Anything that does call one (a built-in voice → draw loop, a fast yes/no decider, a vision grounding step) goes through one Rust trait. It would look like Freefall's `Provider` protocol: `name`, `supports_images`, and `stream(messages, images, tools, max_tokens) -> stream of text`.
  - Each adapter is a thin HTTP client, with no vendor SDK.
  - One "OpenAI-compatible" adapter covers Ollama, LM Studio and vLLM.
  - Anthropic and Gemini get their own small adapters.
  - Keys come only from env vars or the Keychain, never the settings file.
- **Local vision models are an option.** When the provider is local, nothing leaves the machine, so say so in the title bar. Frames are still filtered first: the privacy filter runs whatever the provider.
- **Worth copying from Freefall's provider layer:**
  - a scripted **fake provider** (`fake:demo`) for tests and a no-key demo; portal's e2e harness would use it;
  - **line-by-line command output**, so a reply can be acted on as it streams;
  - **0–1000 normalised coordinates**, so models that see different image sizes all point the same way;
  - a **delta de-duplicator** for providers that resend text on retry;
  - error messages with **keys redacted**.

## Learned from Freefall (lab, 2026-12-17) — awaiting Gabe

Evidence: `lab/freefall/FINDING.md` (branch `lab/freefall`). Freefall's source was read; it was **not run**, pending Gabe's OK. portal was measured on a stand-in screen. A mark appears **within one frame** of the `annotate`/`point` call (the call itself takes 0.7–4 ms). A filtered look at a Retina frame takes 408 ms. The wait users feel is the agent's model.

**Annotation upgrades (priority 1)**

| # | Upgrade | Recommendation |
|---|---|---|
| F1 | **Fix the live overlay so it draws what `annotate` says.** Today an arrow shows as a ring at its tip, a circle as a box, text as a ring, all in one colour. | **Do first** (small, 1–2 days). Draw lines with heads, ellipses, highlights, text and numbers, each in its own colour, with `seconds`. Use the same `Mark` type as the PNG. |
| F2 | **Stroke-in and fade**, as Freefall does: fade in 0.15 s, draw over ~0.45 s with ease-out, fade out 0.8 s. Repaint at 60 fps only while animating. | Yes, with F1. |
| F3 | **Draw outside the frame.** Add a click-through overlay panel per display (non-activating NSPanel, level just under screenSaver, `canJoinAllSpaces \| stationary \| fullScreenAuxiliary \| ignoresCycle`, excluded from capture), so the agent can point at the Dock, a menu or another monitor. | Yes, in draw mode (part 3). Marks outside the frame need the agent to see there too, so start with the frame plus any watched windows. |
| F4 | **Accessibility targets.** List the actionable elements in the frame as `#1…#150` (role, name, frame), so `point #12 "Save"` lands on the real button. Re-check an element before drawing on it, as Freefall does. | Yes. It's also the base for clicking, if that's ever wanted. Skip elements of blocked apps and password fields, and show names as untrusted text. |
| F5 | **Click a mark to dismiss it**, and a "clear marks" hotkey. | Yes, small. |

**Speed upgrades (priority 2)**

| # | Upgrade | Recommendation |
|---|---|---|
| S1 | **Draw while the reply streams.** MCP tool calls arrive whole, so an outside agent can't stream marks. Add a `draw` tool that takes a few marks and returns at once, and tell agents (in the server instructions) to call it early and often rather than one big `annotate` at the end. | Yes: cheap, and it works with every agent. |
| S2 | **Only send changed frames**, downscaled (Freefall: long edge 1280, JPEG 0.7, ≤ 4 fps, plus a 1 s heartbeat). portal already skips unchanged frames and re-reads only changed OCR tiles (0.8.3). | Keep portal's way. Consider a 1280 default for `max_edge` on Retina; the OCR filter still reads full resolution. |
| S3 | **A built-in loop for voice → draw** ("portal, circle the Save button"), using a local or fast provider and Listen, without an outside agent. That's where Freefall's ~1.2 s comes from. | Later (wave 4). It needs the provider interface above. |
| S4 | **A local fast path** for asks that need no model ("clear", "hide the frame"). | Already there for voice phrases; extend it with S3. |

**Clicking and typing (priority 3, estimate only, not for portal now)**
- **About 2–3 weeks on macOS, plus 1–2 weeks for Windows.**
  - The input itself is small: CGEvent clicks and typing take 1–2 days.
  - Accessibility targets (F4) take 4–6 days, and drawing gets them anyway.
  - The safety work is the real cost, 4–6 days: confirming risky actions, refusing blocked apps and password fields, an Esc kill switch, per-session opt-in, and logging every action.
- Clicking was outside portal's original scope (watch, filter, point and draw), not ruled out. Adding it would change the security story the audit checked: today no tool can act on the user's apps, so the safety pieces above have to ship together with the input.
- **Recommendation:** not now; annotation and speed first. When it's wanted, build F4 first and keep clicking a separate, opt-in tool.

## Also for Gabe (not wave 3): open source and launch

These came from the open-source audit (2026-12-16) and from a launch review. Nothing here has been decided or changed except where it says "done".

| # | Question | Recommendation |
|---|---|---|
| G1 | **Create `Gabriel-is/porthole` as a private repo?** porthole has no git remote yet, so there are no PRs, no CI and no Releases. | Yes, private until launch. The update check in `src/update.rs` points at `Gabriel-is/portal`, so either name the repo that or change the constant at the same time. |
| G2 | **Rewrite git history to fix the author identity?** All 57 commits use `<user>@<host>.local` (a local username and hostname), as a real name, "portal" or "porthole". | Yes, before the repo goes public: a one-time `git filter-repo --mailmap` to `Gabriel-is <211889516+Gabriel-is@users.noreply.github.com>`, and set that identity in this repo's git config. I didn't rewrite anything. |
| G3a | **One name everywhere (from the 2026-12-17 audit).** Today: crate and app `portal`, repo folder `porthole`, LICENSE "The porthole authors", updater repo `Gabriel-is/portal` (`src/update.rs`), bundle ID `dev.portal-mcp.app`. The auditor wants a single settled name and updater repo before publishing. | Settle it together with G1 and G3: whichever name wins goes into the repo, `REPO`, the bundle ID, the MCP server name and the LICENSE line in one release. Not changed. |
| G3 | **Rename "Portal" to "Porthole"?** The launch review's case: "Portal" belongs to Valve's game and Meta's device, is unsearchable, and is a trademark risk. "Porthole" is the repo name, distinctive, and fits the framed window. | Your call. If yes, check the trademark and domain first, and rename the app, the bundle ID and the MCP server name together in one release. |
| G4 | **License model.** Your decision log says AGPL-3.0 for every personal project, so portal is now AGPL-3.0-only (done). The launch review suggests open core: the overlay, MCP and all redaction free, with paid conveniences. | Both work, since you hold all the copyright: AGPL for the public code, plus a commercial licence for paid tiers later if you want. **Never paywall redaction** (The launch review's point, and it's right). The sent-to-AI log should stay free too, because it's a safety feature, even though The launch review lists an audit log under Team. |
| G5 | **Launch prep.** The launch review's list: a signed and notarized build, a 30-second demo GIF of a key being blacked out, MCP registry listings, Show HN framed on security, and never the same week as Scrub. | Notarizing needs the paid Developer ID, which is already waiting on you. The demo GIF can be made from stand-ins with `examples/leak_image.rs`. |
| G6 | Default title rules for employer names. | Checked: the defaults are only Incognito, Private Browsing and InPrivate. Nothing names an employer. |

Done in the audit: AGPL `LICENSE` and Cargo/plugin metadata. Every dependency licence is AGPL-compatible (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, CDLA-Permissive). gitleaks found no real secrets in the history: the hits are fake test fixtures, and they're allow-listed in `.gitleaks.toml`. I also removed a local path from a test, made the README followable for a newcomer (requirements, the Screen Recording permission, Listen, licence), and enabled CI on `master`.
