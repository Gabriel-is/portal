# End-to-end test round

`python3 -I tests/e2e.py` builds portal with `--features e2e` (into `target/e2e`) and drives throwaway instances on port 7991. They use a scratch HOME and stand-in screen images with fake secrets, and they never capture the real screen, read real window titles, or use the mic. About 2 minutes. The exit code is the number of failures.

## What it covers (from the 0.6–0.8.2 manual round)

| Round item | Automated check |
|---|---|
| 4. Hidden areas | Fake secrets never reach the agent's text. The agent is told areas were hidden. Normal text stays readable |
| 6. Listen and "portal, go dark" | Speech is kept. A spoken password is hidden. Go dark sets private and stops watching. The agent only gets "user went private". The lead-up is dropped. A bare "I'm back" does nothing. "porter, I'm back" comes back, and watching resumes. Private speech stays dropped |
| 7. Title bar at the edges | On top in mid-screen, below at the top edge, a pill at full height |
| 9. Idle | Reaches "idle" on a still screen. A visible change is still kept |
| 10. Placement memory | Saved on quit. The frame comes back where it was |
| Privacy settings | Tightening applies at once, loosening waits for Allow |
| Blocked apps | A blocked app's window is reported as hidden, not by name |
| Pause | Pause stops watching. No tool lets an agent start watching |
| 2. While paused | The setting is accepted (how it looks is manual) |
| Annotate and save | save_frame and annotate save into the user's folder, the marked copy differs from the frame, a portal screenshot can be the source, other files are refused, point puts a marker on screen |

CI runs this on every PR (`e2e` job in `.github/workflows/ci.yml`).

## Still needs eyes (Gabe's short list)

1. **Minimise, then press a hotkey:** portal comes back, and also restores from the Dock. This is window-manager behaviour.
2. **While paused, thin border or hidden:** how it looks, and that clicks pass through.
3. **Frame it follows a real window** as you move it.
4. **The "● N hidden" chip** and Ctrl+Option+Cmd+O outlines: how they look.
5. **Rex pane** via Windows → Rex panes. This needs Rex.
6. **Real mic:** say "portal, go dark" mid-sentence, and "portal, I'm back" on the first try.
7. **Dragging the frame to the top edge live:** the bar flips without flicker.
8. **Place menu:** halves, quarters, next display.
9. **Typing in the frame:** frames are kept (real input events).
10. **Settings → Listen:** the mic meter moves while you talk.
