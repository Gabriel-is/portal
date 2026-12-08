# porthole

Frame part of your screen with an overlay window. Your AI agent (Claude Code, or any MCP client) watches that part of the screen live, so you can stop taking screenshots and pasting them.

- **look**: see the framed area right now
- **recent**: replay the frames that changed in the last N seconds ("watch me reproduce this bug")
- **wait_for_change**: block until something changes, then return it (live watching)
- **say**: put a short message in porthole's title bar
- **point**: draw a marker on your screen ("click here")
- **status**: is it capturing, where, how many frames are buffered

It is one small Rust binary for macOS (Apple Silicon and Intel) and Windows. It captures a few frames a second, keeps only the frames that changed (up to the last 240), and serves them over MCP's Streamable HTTP transport on `127.0.0.1:7878`. Nothing leaves your machine unless you forward that port.

## Use it

```sh
cargo build --release
./target/release/porthole            # or: scripts/bundle-macos.sh && open target/Porthole.app
claude mcp add --transport http porthole http://127.0.0.1:7878/mcp
```

1. Drag the blue frame over the area you want to share, and resize it from the bottom-right corner.
2. Press **Watch** or the hotkey: **Ctrl+Option+Cmd+P** on macOS, **Ctrl+Alt+Shift+P** on Windows. The frame turns red and clicks pass through it to your apps.
3. Tell Claude "look at porthole", or "watch me reproduce this, then check `recent`".
4. Press the hotkey again to stop capturing and move the frame.

The frame and the title bar are drawn outside the captured area, so they never show up in the frames. Markers from `point` are drawn inside the area, so they do.

### macOS permission

The first capture asks for **Screen Recording** permission. Grant it in System Settings › Privacy & Security › Screen Recording, then restart porthole. Until you do, macOS returns blank frames. Run it as `Porthole.app` (from `scripts/bundle-macos.sh`) so the grant belongs to porthole and not to your terminal. A rebuilt bundle may need the grant again.

## Over SSH

porthole has to run on the machine whose screen you want to share, inside that machine's logged-in desktop session. The agent can run anywhere that can reach the port.

**Agent on the remote machine, sharing your local screen** (e.g. on the MacBook, SSH'd into the Mini where Claude runs):

```sh
# on the MacBook: run porthole, then forward its port to the Mini
ssh -R 7878:127.0.0.1:7878 mini
# on the Mini
claude mcp add --transport http porthole http://127.0.0.1:7878/mcp
```

**Sharing the remote machine's screen** (start porthole on the Mini's desktop from an SSH shell):

```sh
ssh mini 'open -a ~/Applications/Porthole.app --args --watch'
```

`--watch` starts capturing right away. Someone at that screen still has to place the frame. On Windows, start it from a desktop session: processes started by an SSH service can't see the desktop.

**Listening beyond localhost** (LAN/Tailscale) needs a token:

```sh
PORTHOLE_TOKEN=$(openssl rand -hex 16) porthole --bind 0.0.0.0
claude mcp add --transport http porthole http://host:7878/mcp --header "Authorization: Bearer $PORTHOLE_TOKEN"
```

## Options

| | |
|---|---|
| `--port N` / `PORTHOLE_PORT` | port (default 7878) |
| `--bind ADDR` | listen address (default 127.0.0.1; anything else requires `PORTHOLE_TOKEN`) |
| `--watch` | start capturing at launch |
| `PORTHOLE_TOKEN` | require `Authorization: Bearer <token>` |

## Not yet

- Linux (xcap supports it; the overlay needs testing on X11/Wayland)
- Recording mouse clicks and keys alongside the frames
- Letting the agent click or type (use a computer-use tool for that today)

## License

MIT
