# portal

Frame part of your screen with an overlay window. Your AI agent watches that area live over MCP, so you can stop taking screenshots and pasting them. It works with Claude Code, other MCP clients and local models.

Before a frame ever leaves portal, it's filtered on your machine:
- windows of blocked apps (password managers by default) are blacked out
- on-device OCR finds anything that looks like a secret (API keys, tokens, passwords, private keys, credentials in URLs) and blacks it out
- watched frames stay in memory, for two minutes at most, and are dropped when you pause. The only images written to disk are screenshots: the ones you take, and the ones an agent saves when you ask (to `~/Pictures/portal`, after the same filtering). See [What portal stores and sends](#what-portal-stores-and-sends)

It's one small Rust binary for macOS (Apple Silicon and Intel) and Windows.

## Install

- **macOS:** download `portal-aarch64-apple-darwin.dmg` (Apple Silicon) or `portal-x86_64-apple-darwin.dmg` (Intel) from Releases, open it, and drag Portal to Applications. Builds aren't signed yet, so the first time, right-click Portal › Open › Open. Then allow it under System Settings › Privacy & Security › Screen Recording and reopen it.
- **Windows:** download `portal-x86_64-pc-windows-msvc.zip`, unzip, run `portal.exe` (SmartScreen: More info › Run anyway).

After that, portal updates itself.

## Quick start (from source)

You need:
- **Rust**, current stable, from [rustup.rs](https://rustup.rs) (`rustup update` if you already have it)
- **CMake** and a C/C++ compiler, to build whisper.cpp for Listen: on macOS `xcode-select --install` and `brew install cmake`; on Windows, Visual Studio Build Tools with C++ and CMake
- macOS 12.3 or newer, or Windows 10/11

```sh
git clone https://github.com/Gabriel-is/portal && cd portal
cargo build --release
scripts/bundle-macos.sh && open target/Portal.app       # macOS; on Windows run target/release/portal.exe
scripts/dmg-macos.sh                                    # optional: target/Portal.dmg
claude mcp add portal -- /Applications/Portal.app/Contents/MacOS/portal stdio
```

The first time it opens, macOS asks for Screen Recording permission. Grant it, then quit and reopen portal. If you build often, sign each build with the same identity (set `PORTAL_SIGN_IDENTITY`, or have an Apple Development certificate in your keychain) so macOS keeps the permission between rebuilds. Unsigned builds work, but you'll be asked again after each one.

Then ask Claude to "set up portal". The bundled skill walks you through privacy, token and capture settings in the conversation.

### Using the overlay

| | |
|---|---|
| **Move** | drag the title bar (or anywhere inside while paused) |
| **Resize** | drag any edge or corner |
| **Watch / Pause** | the button in the title bar, or **Ctrl+Option+Cmd+P** (macOS) / **Ctrl+Alt+Shift+P** (Windows) |
| **Quit** | ✕ in the title bar |

While watching, the frame is red and clicks pass through the inside to your apps. The title bar and edges stay clickable. The border flashes white whenever the agent takes a look. The title bar shows the agent's messages and an estimate of the tokens sent.

## What the agent gets

| Tool | |
|---|---|
| `look` | the frame now; `format: "text"` returns just the words on screen (a fraction of the tokens), `detail: "low"` returns a small image |
| `recent` | the frames that changed in the last N seconds ("watch me reproduce this bug") |
| `wait_for_change` | blocks until the screen changes; for watching live |
| `context` | which apps and windows are in the frame, so the agent can dig in with better tools (the browser, the repo, the app's own API) |
| `say`, `point` | a message in the title bar; a marker on your screen |
| `usage` | estimated tokens sent, the budget, and the cost per frame |
| `get_config`, `set_config` | read and change settings |
| `pause`, `status` | |
| `save_frame` | save the current filtered frame to your screenshot folder |
| `recent_captures` | paths of your latest screenshots |
| `show_checklist`, `update_checklist`, `checklist_status`, `show_note`, `clear_overlay` | a floating card beside the frame: steps you tick, or the agent ticks as it watches |
| `draw` | the agent draws arrows, boxes, circles, highlights and numbers on your screen as it explains |
| `annotate` | the agent marks up a frame or screenshot and saves an annotated copy |
| `next_input`, `inputs` | for an orchestrator agent: your screenshots and ticks as input events |

It also provides the `setup` and `watch` prompts (slash commands in Claude Code), the `portal://skill` and `portal://config` resources, and server instructions that every MCP client receives on connect. `portal skill` prints the full skill.

## Portal a window

Click **Windows** on the frame to list the windows on your desktop.
- **Tick** one or more to watch them directly. The agent sees each one even when it's covered, and `look` returns the newest frame from each. Minimised windows can't be seen, and windows blocked by your privacy settings can't be picked.
- **Frame it** moves the portal frame around a window. If the window reaches the top of the screen, portal also watches it directly, so nothing hides under the frame's title bar.

While watching, the frame outlines every area hidden from the agent (secrets, blocked apps) and says so in the status bar. If a capture fails, the frame dims and shows the reason.

## Listen (optional)

portal can also listen, so your agent knows what you just said as well as what's on screen.

- Turn it on with **Ctrl+Option+Cmd+L** (Windows: **Ctrl+Alt+Shift+L**) or in Settings › Listen. It's off every time portal starts, and an agent can't turn it on.
- Speech is turned into text on your machine with [whisper.cpp](https://github.com/ggerganov/whisper.cpp). The model (base.en, 148 MB) downloads once from Hugging Face when you click Download, and is checked against its published checksum.
- Audio is never saved. The text is scrubbed like the screen (anything after "my password is", "PIN:" and similar is hidden) and kept in memory for 5 minutes.
- Say **"portal, go dark"** to stop watching and listening at once. What you said in the last 15 seconds is dropped too, and your agent only hears "user went private". Say **"portal, I'm back"** to come back. "Don't listen" and "don't watch" turn off just one side.
- While you're dark, the mic stays on and your speech is still turned into text on your machine, so portal can hear "portal, I'm back". That text is dropped as soon as it's checked. It isn't kept or sent. To turn the mic off completely, turn Listen off (the hotkey or Settings).
- Agent tools: `listen` (what you said recently) and `wait_for_speech`.

## Sent to AI log

To check exactly what your agent got, tick **Keep a copy of everything sent to AI** in the panel's **Sent to AI** tab. From then on portal keeps each image and text it sends to an agent, as sent: already filtered, so hidden things stay hidden. Each entry shows the time, the tool and which agent asked. The log is off by default and stays on your machine (in portal's settings folder, under `sent/`). It keeps 3 days or 200 MB, oldest first, and **Clear** wipes it. An agent can't turn it on or keep it longer without your Allow.

## Screenshots

portal also replaces a basic screenshot tool:

- **Alt+Enter**: the screen under the mouse freezes. Drag a box. portal saves it to `~/Pictures/portal` and copies the image.
- **Ctrl+Alt+Enter**: the same, but copies only the file path, ready to paste into a terminal or chat.
- Esc or right-click cancels.

Screenshots go through the same privacy filter as frames (turn that off in Settings if you want raw shots). Set the folder, PNG or JPG, the shortcuts, and an expiry in days; expiry only ever deletes files named `portal_…`.

## Privacy

Settings live in `portal config-path` (JSON). The agent can change them with `set_config`, and so can you, by editing the file and restarting portal.

| Setting | Default | |
|---|---|---|
| `privacy.redact_secrets` | on | on-device OCR (Apple Vision, Windows OCR) plus secret patterns and an entropy check |
| `privacy.fail_closed` | on | if OCR fails, withhold the frame rather than send it unredacted |
| `privacy.blocked_apps` | password managers | their windows are blacked out wherever they show in the frame |
| `privacy.blocked_title_words` | Incognito, Private Browsing, InPrivate | windows with these words in the title are blacked out |
| `privacy.extra_secret_patterns` | none | your own regexes |
| `privacy.redact_emails` | off | |
| `privacy.share_window_titles` | on | off = the agent only learns app names |
| `capture.keep_seconds` | 120 | how far back `recent` can go |

**An agent can't loosen privacy on its own.** Tightening (block another app, add a pattern) applies at once. Loosening (unblock an app, turn off redaction, keep frames longer, raise the token budget) shows **Allow / Deny** in portal's title bar, and only a click from you approves it. Something on screen telling the agent to turn off redaction gets nowhere.

**Check the redaction yourself:** `portal preview screenshot.png out.png` shows what portal would send for a screenshot.

**What it can't promise:** redaction is best effort. OCR can miss tiny, blurred or stylised text, and a secret split across lines, or one that looks like ordinary words, can get through. Block whole apps for anything that must never be seen. The agent's provider sees whatever portal sends: use a local model if frames must stay on your machine.

## Tokens

Each image is estimated with the published rules for the model family in `tokens.model` (`claude`, `openai`, `gemini` or `generic`). Text is estimated at about 4 characters per token. Your client's own count is the real number.

- `tokens.max_tokens_per_image` (default 1600): bigger images are scaled down to fit
- `tokens.session_budget` (default off): stop sending images after N estimated tokens
- `capture.max_edge`, `capture.grayscale`, `capture.fps`: smaller, cheaper frames

Frames are stored only when the screen actually changes, so a still screen costs nothing.

**Token meter.** The title bar shows the running estimate (and fills toward your budget if you set one). Turn it off in Settings › Capture (`ui.token_meter`).

**In your status line.** `portal usage` prints a short line such as `● portal 12.4k tok` (● watching, ○ paused) and prints nothing when portal isn't running. `portal usage --json` gives the full numbers; `GET http://127.0.0.1:7878/usage` serves the same JSON. For Claude Code, add it to the command your `statusLine` runs, for example:

```sh
echo "$(your-existing-status) $(/Applications/Portal.app/Contents/MacOS/portal usage)"
```

## Local models and other clients

portal is a standard MCP server and doesn't care which model is on the other end.

- **HTTP clients:** `http://127.0.0.1:7878/mcp` (your port may differ; see `portal --help`), with the header `Authorization: Bearer <portal token>` (Streamable HTTP, JSON responses)
- **stdio-only clients** (many local-model apps): command `portal`, args `["stdio"]`. It bridges to the running portal app.
- **Text-only models:** ask for `format: "text"`; the agent gets the OCR'd, redacted screen text.

## Over SSH

portal runs on the machine whose screen you share, in its logged-in desktop session. The agent can run anywhere that can reach the port.

```sh
# Agent on the remote box, sharing your local screen: run portal locally, then
ssh -R 7878:127.0.0.1:7878 remote-host
# Sharing a remote Mac's screen from an SSH shell (someone at that screen places the frame):
ssh mac 'open -a ~/Applications/Portal.app --args --watch'
```

On Windows, start portal from a desktop session: processes started by an SSH service can't see the desktop.

Use an SSH tunnel (above) to reach portal from another machine. portal speaks plain HTTP, so don't expose it on a network address: `--bind` exists, but anyone on that network who learns the token could read your screen.

## Security notes

- portal listens on localhost only by default. It rejects requests from web pages (Origin check) and DNS-rebinding attempts (Host check).
- Each user on the machine gets their own port (7878 for the first, then 7879…) and an access token in their own settings folder that only they can read. Another user's agents can't see your screen. `portal stdio` reads the token for you; HTTP clients send `Authorization: Bearer $(portal token)`.
- Only you can start capture. An agent can pause it, but can't resume it.
- portal never logs screen content.

## What portal stores and sends

On disk:
- **Settings and the access token**: in `~/Library/Application Support/portal` (Windows: `%APPDATA%\portal`), readable only by you. The settings folder also remembers where you placed the frame on each monitor setup.
- **Screenshots**: in `~/Pictures/portal`, filtered for secrets and blocked apps unless you turn that off. These are the ones you take, plus any image an agent saves with `save_frame`. Set `shots.expire_days` to have old ones deleted.
- **The Listen model**, if you download it.
- No watched frames, audio or transcripts.

Over the network (nothing else, and no telemetry):
- **The update check**: once a day, portal asks GitHub's releases API whether there's a newer version. Turn it off in Settings (`ui.check_updates`). Updates are downloaded from GitHub Releases and checked against the release's SHA-256.
- **The Listen model download**: from Hugging Face, only when you click Download.
- **Hooks you set up** that post to a URL. Those may only go to this machine (localhost).

## Claude Code plugin

The repo includes `.claude-plugin/` (manifest plus marketplace), so it can be added as a plugin that bundles the MCP connection. The plugin layout is untested so far.

## Not yet

- Linux (capture works through xcap; overlay, OCR and window list need work)
- Accessibility-tree text (more exact than OCR, and finds password fields by type)
- Hot-reloading the settings file
- Signed and notarized builds (until then, macOS Gatekeeper and Windows SmartScreen will warn)

## License

[AGPL-3.0-only](LICENSE). The dependencies are all under permissive licenses that are compatible with it (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, CDLA-Permissive). The whisper models are MIT, from OpenAI via whisper.cpp.
