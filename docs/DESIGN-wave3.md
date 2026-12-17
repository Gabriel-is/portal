# Wave 3 design (0.9): sent-to-AI log, hide overrides, draw mode, GIF/video

**Status: awaiting Gabe's approval.** Nothing here is built yet. Written 2026-12-16 from roadmap sections 1e, 3, 4 and 4c. Answer the questions under each feature (a one-word answer is fine) and say "approved", and the next session builds it in the order below, one small bite at a time, with a version bump and a test round per bite.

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
- Marks use the same `annotate::Mark` type and renderer that agents use. The overlay draws them live, and capture burns them into the frame copy before privacy filtering.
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
