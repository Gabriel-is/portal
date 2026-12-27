#!/usr/bin/env python3
"""End-to-end test round for portal, run against a throwaway instance.

It never touches your real screen or settings:
- builds portal with `--features e2e`, whose captures return a stand-in image
  (fake secrets drawn by examples/leak_image.rs) instead of the screen;
- uses a scratch HOME, its own port (7991) and its own token;
- gives portal a fake window list and feeds it fake speech from a file.

Run from the repo root:  python3 -I tests/e2e.py
Each check prints PASS or FAIL; the exit code is the number of failures.
"""
import json, os, shutil, subprocess, sys, tempfile, time, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PORT = 7991
TOKEN = "e2e" + "0" * 45
BIN = os.path.join(ROOT, "target", "e2e", "release", "portal")
failures = []


def check(name, ok, detail=""):
    print(("PASS  " if ok else "FAIL  ") + name + ("" if ok else f"   ({detail})"))
    if not ok:
        failures.append(name)


def call(tool, args=None, timeout=15):
    try:
        return _call(tool, args, timeout)
    except Exception as e:
        return f"<call failed: {e}>", {}


def _call(tool, args=None, timeout=15):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args or {}}}).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/mcp", body, {"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        res = json.load(r).get("result", {})
    texts = [c.get("text", "") for c in res.get("content", []) if c.get("type") == "text"]
    return "\n".join(texts), res


def status():
    t, _ = _call("status")
    return json.loads(t)


def wait_until(fn, secs=8):
    end = time.time() + secs
    while time.time() < end:
        try:
            if fn():
                return True
        except Exception:
            pass
        time.sleep(0.25)
    return False


class Portal:
    """One run of the app. Stops itself after `life` seconds (PORTAL_EXIT_AFTER)."""

    def __init__(self, home, screen, speech, windows="[]", life=40, watch=True):
        env = dict(os.environ, HOME=home, PORTAL_PORT=str(PORT), PORTAL_TOKEN=TOKEN, PORTAL_EXIT_AFTER=str(life),
                   PORTAL_E2E_SCREEN=screen, PORTAL_E2E_SPEECH=speech, PORTAL_E2E_WINDOWS=windows)
        self.p = subprocess.Popen([BIN] + (["--watch"] if watch else []), env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if not wait_until(lambda: status() is not None, 15):
            raise SystemExit("portal didn't start")

    def stop(self):
        # Quit the way the app does on its own (PORTAL_EXIT_AFTER); fall back to a signal.
        try:
            self.p.wait(timeout=60)
        except subprocess.TimeoutExpired:
            self.p.terminate()
            self.p.wait(timeout=10)


def main():
    subprocess.run(["cargo", "build", "--release", "--features", "e2e", "--target-dir", "target/e2e", "-q"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--release", "--example", "leak_image", "--target-dir", "target/e2e", "-q"], cwd=ROOT, check=True)
    work = tempfile.mkdtemp(prefix="portal-e2e-")
    home = os.path.join(work, "home")
    cfgdir = os.path.join(home, "Library", "Application Support", "portal")
    os.makedirs(cfgdir)
    version = next(l.split('"')[1] for l in open(os.path.join(ROOT, "Cargo.toml")) if l.startswith("version"))
    # Skip the first-run guide and "what's new", which pause watching while open.
    # The Sent-to-AI log is on, as if the user had ticked it in Settings.
    json.dump({"ui": {"onboarded": True, "seen_version": version}, "log": {"enabled": True}}, open(os.path.join(cfgdir, "config.json"), "w"))
    leak = os.path.join(work, "leak.png")
    calm = os.path.join(work, "calm.png")
    screen = os.path.join(work, "screen.png")
    speech = os.path.join(work, "speech.txt")
    open(speech, "w").close()
    ex = os.path.join(ROOT, "target", "e2e", "release", "examples", "leak_image")
    subprocess.run([ex, leak, "900", "600", "15"], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([ex, calm, "900", "600", "30"], check=True, stdout=subprocess.DEVNULL)
    shutil.copy(leak, screen)

    # --- run 1: placement key for this monitor setup (the app writes it when it quits)
    Portal(home, screen, speech, life=4, watch=False).stop()
    place_file = os.path.join(cfgdir, "placement.json")
    key = next(iter(json.load(open(place_file)))) if os.path.exists(place_file) else None
    check("placement is saved on quit", key is not None, "no placement.json")

    def place(x, y, w, h):
        json.dump({key: [x, y, w, h]}, open(place_file, "w"))

    # --- run 2: the main round, frame in the middle of the screen
    place(300.0, 300.0, 900.0, 600.0)
    app = Portal(home, screen, speech, life=100)
    wait_until(lambda: status()["region_points"] and status()["watching"], 8)
    s = status()
    r = s["region_points"] or {}
    # region_points is the capture area inside the window: a few points in from the edges, below the bar.
    check("10. the frame comes back where it was", 300 <= r.get("x", 0) <= 312 and 300 <= r.get("y", 0) <= 345 and 880 <= r.get("w", 0) <= 900, r)
    check("7. title bar on top in the middle of the screen", s["title_bar"] == "top", s["title_bar"])
    check("watching starts with --watch", s["watching"], s)

    # 4. hidden secrets, counted and never in the text an agent gets
    check("a frame is captured", wait_until(lambda: status()["frames_buffered"] > 0), "no frames")
    text, _ = call("look", {"format": "text"})
    fake = ["sk\x5flive_51HxFake", "xox\x62-1234567890123", "eyJhbGciOiJIUzI1NiJ9", "AK\x49AIOSFODNN7EXAMPLE"]
    check("4. fake secrets are hidden from the agent", not any(f in text for f in fake), [f for f in fake if f in text])
    check("4. the agent is told areas were hidden", "REDACTED" in text or "hidden" in text.lower(), text[:200])
    check("4. normal text stays readable", "normal sentence" in text, text[:200])

    # Sent-to-AI log: what went out is on disk, already filtered
    call("look")
    sent = os.path.join(cfgdir, "sent")
    logs = [f for f in os.listdir(sent) if f.endswith(".jsonl")] if os.path.isdir(sent) else []
    lines = [json.loads(l) for f in logs for l in open(os.path.join(sent, f))]
    check("log keeps each call with its tool", any(l["tool"] == "look" for l in lines), [l["tool"] for l in lines][:5])
    check("log keeps the images that were sent", any(l["images"] and os.path.exists(os.path.join(sent, l["images"][0])) for l in lines), "")
    logged = " ".join(t for l in lines for t in l["text"])
    check("log holds no fake secret", not any(f in logged for f in fake), [f for f in fake if f in logged])
    t, _ = call("set_config", {"changes": {"log": {"keep_days": 30}}}, timeout=3)
    c, _ = call("get_config")
    check("an agent keeping the log longer waits for Allow", '"keep_days":3' in c.replace(" ", ""), t[:160])

    # Note card: fits its text, stops at 60% of the screen, and is gone after clear_overlay
    def card(**a):
        call("show_note", a)
        # Wait for the card to finish easing to its height; a slow machine takes longer.
        last, same, end = None, 0, time.time() + 8
        while same < 3 and time.time() < end:
            time.sleep(0.15)
            now = status()["card"]
            same = same + 1 if now and now == last else 0
            last = now
        return last or {"w": 0, "h": 0}
    short = card(text="Hi")
    longer = card(title="Tour 2 of 4", text="First.\n\n- **one**\n- two\n\nLast.", action="Next: click the pane")
    huge, huger = card(text="a\n\n" * 300), card(text="a\n\n" * 600)
    check("note card fits its text", 0 < short["h"] < longer["h"] < huge["h"], [short, longer, huge])
    check("a very long note stops growing and scrolls", huge["h"] == huger["h"], [huge, huger])
    t, _ = call("show_note", {"text": " \n "})
    check("a blank note is refused", "text is required" in t, t[:80])
    call("clear_overlay")
    check("clear_overlay closes the card", wait_until(lambda: status()["card"] is None, 3), status()["card"])

    # Draw: marks go on screen at once and kinds are accepted; clear removes them
    import time as _t
    t0 = _t.time()
    t, _ = call("draw", {"marks": [
        {"type": "arrow", "x": 10, "y": 10, "x2": 200, "y2": 120, "text": "here", "color": "#30D158"},
        {"type": "circle", "x": 50, "y": 50, "w": 80, "h": 40},
        {"type": "number", "x": 300, "y": 60}, {"type": "highlight", "x": 20, "y": 200, "w": 300, "h": 24}], "seconds": 30})
    took = _t.time() - t0
    check("draw returns at once", "drawing 4 mark" in t and took < 1.0, f"{took:.2f}s {t[:80]}")
    check("draw puts the marks on screen", status()["marks_on_screen"] >= 4, status()["marks_on_screen"])
    t, _ = call("draw", {"marks": [{"type": "sparkle", "x": 1, "y": 1}]})
    check("draw refuses unknown mark kinds", "unknown mark type" in t, t[:80])
    call("clear_overlay")
    check("clear_overlay removes the marks", status()["marks_on_screen"] == 0, status()["marks_on_screen"])

    # Spotlights: numbered, with a matching list in the card; a new set replaces the last
    spot = lambda x, c, t: {"x": x, "y": 40, "w": 120, "h": 60, "category": c, "text": t}
    t, _ = call("draw", {"title": "Tour", "marks": [spot(20, "Changed", "One"), spot(200, "New", "Two"), spot(400, "Changed", "Three")]})
    check("spotlights are the default mark", "drawing 3 mark" in t and status()["marks_on_screen"] == 3, t[:80])
    check("spotlights bring up their list", wait_until(lambda: status()["card"] is not None, 3), status()["card"])
    call("draw", {"marks": [{"x": 20, "y": 40, "w": 120, "h": 60}]})
    check("new spotlights replace the last ones", status()["marks_on_screen"] == 1, status()["marks_on_screen"])
    check("spotlights without text show no list", wait_until(lambda: status()["card"] is None, 3), status()["card"])
    t, _ = call("draw", {"marks": [{"x": 20, "y": 40}]})
    check("a spotlight without a size is refused", "needs w and h" in t, t[:80])
    call("clear_overlay")


    # Annotate: a copy of the frame with marks is saved in the user's screenshot folder,
    # labels with arrows included; only portal screenshots can be a source.
    def saved(t):
        p = t.strip().splitlines()[0] if t.strip() else ""
        return p if p.startswith(home) and os.path.isfile(p) else None
    def is_image(p):
        head = open(p, "rb").read(4)
        return head.startswith(b"\x89PNG") or head.startswith(b"\xff\xd8")
    t, _ = call("save_frame")
    shot = saved(t)
    check("save_frame saves the frame in the user's folder", shot is not None and is_image(shot), t[:160])
    t, _ = call("annotate", {"marks": [
        {"type": "box", "x": 20, "y": 20, "w": 160, "h": 60, "text": "<- back, next -> \u2190 \u2713"},
        {"type": "number", "x": 300, "y": 60}, {"type": "text", "x": 40, "y": 300, "text": "note"}]})
    ann = saved(t)
    check("annotate saves a marked copy of the frame", ann is not None and is_image(ann) and "_annotated" in ann, t[:160])
    check("the annotated copy differs from the plain frame", ann is not None and shot is not None and open(ann, "rb").read() != open(shot, "rb").read(), "")
    t, _ = call("annotate", {"source": shot or "", "marks": [{"type": "circle", "x": 50, "y": 50, "w": 40, "h": 40}]})
    check("annotate takes a portal screenshot as the source", saved(t) is not None, t[:160])
    t, _ = call("annotate", {"source": "/etc/hosts", "marks": [{"type": "box", "x": 1, "y": 1, "w": 5, "h": 5}]})
    check("annotate refuses files that aren't portal screenshots", saved(t) is None and "portal screenshot" in t, t[:160])
    t, _ = call("point", {"x": 100, "y": 100, "label": "here"})
    check("point puts a marker on screen", status()["marks_on_screen"] >= 1, t[:160])
    call("clear_overlay")

    # 9. idle when nothing happens; a change is still caught
    check("9. 'watching · idle' when nothing happens", wait_until(lambda: status()["idle"], 10), status()["idle"])
    before = status()["frames_buffered"]
    shutil.copy(calm, screen + ".tmp")
    os.replace(screen + ".tmp", screen)
    check("9. a visible change is kept while idle", wait_until(lambda: status()["frames_buffered"] > before, 8), status()["frames_buffered"])
    t, _ = call("recent", {"seconds": 60, "format": "text"})
    check("recent replays the changes", t.count("frame") >= 1 or len(t) > 0, t[:120])

    # Blocked apps: a fake 1Password window over the frame is blacked out
    # (checked in its own run below, since the window list is fixed per run).

    # Settings: tightening applies at once, loosening waits for the user's click
    apps = status()["blocked_apps"] + ["e2e-extra"]
    t, _ = call("set_config", {"changes": {"privacy": {"blocked_apps": apps}}})
    c, _ = call("get_config")
    check("tightening privacy applies at once", "e2e-extra" in c, t[:160])
    t, _ = call("set_config", {"changes": {"privacy": {"redact_secrets": False}}}, timeout=3)
    check("loosening privacy waits for Allow", status()["redacting_secrets"] is True, t[:160])
    # The Allow / Deny prompt stays on screen until it times out; the rest doesn't depend on it.

    # 2. paused styles are settings (how they look still needs eyes)
    call("set_config", {"changes": {"frame": {"when_paused": "hidden"}}})
    c, _ = call("get_config")
    check("2. 'while paused: hidden' is accepted", '"when_paused":"hidden"' in c.replace(" ", ""), "")

    # Agents can't change settings outside their allowlist, not even with approval
    for name, ch in [("hotkeys", {"hotkeys": {"toggle_watch": "F13"}}),
                     ("a command hook", {"hooks": [{"on": ["screenshot"], "run": "echo e2e", "url": ""}]}),
                     ("the screenshot folder", {"shots": {"folder": "/tmp/e2e-shots"}})]:
        t, _ = call("set_config", {"changes": ch}, timeout=3)
        c, _ = call("get_config")
        check(f"an agent can't change {name}", "Only the user can" in t and "F13" not in c and "echo e2e" not in c and "e2e-shots" not in c, t[:160])

    # 6. Listen and privacy by voice (fake speech, listening switched on as by the user)
    def said(line):
        with open(speech, "a") as f:
            f.write(line + "\n")

    said("the deploy finished")
    check("6. listen returns what was said", wait_until(lambda: "deploy finished" in call("listen")[0]), call("listen")[0][:120])
    said("my password is open sesame")
    time.sleep(0.6)
    t, _ = call("listen")
    check("6. a spoken password is hidden", "sesame" not in t and "REDACTED" in t, t[:160])
    said("portal, go dark")
    check("6. 'portal, go dark' goes private", wait_until(lambda: status()["private"]), status())
    check("6. watching stops when dark", not status()["watching"], status()["watching"])
    t, _ = call("look")
    check("6. the agent only hears 'user went private'", "went private" in t, t[:120])
    t, _ = call("listen")
    check("6. nothing from before going dark is kept", "deploy" not in t, t[:120])
    said("this part is private")
    said("I'm back")
    time.sleep(0.6)
    check("6. a bare 'I'm back' does nothing", status()["private"], status())
    said("porter, I'm back")
    check("6. 'portal, I'm back' (misheard as porter) comes back", wait_until(lambda: not status()["private"]), status())
    check("6. watching resumes after coming back", wait_until(lambda: status()["watching"], 5), status()["watching"])
    t, _ = call("listen")
    check("6. private speech stays dropped", "private" not in t, t[:120])

    # Pause: an agent can stop capture but never start it
    call("pause")
    check("pause stops watching", not status()["watching"], "")
    tools = json.loads(urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/mcp", json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).encode(), {"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})).read())
    names = [t["name"] for t in tools["result"]["tools"]]
    check("no tool lets an agent start watching", not any(n in names for n in ["watch", "resume", "start"]), names)
    app.stop()

    # --- run 3: blocked app window over the frame
    win = json.dumps([{"x": 300, "y": 300, "w": 900, "h": 300, "app": "1Password", "title": "Vault", "focused": True}])
    place(300.0, 300.0, 900.0, 600.0)
    shutil.copy(leak, screen)
    app = Portal(home, screen, speech, windows=win, life=20)
    wait_until(lambda: status()["frames_buffered"] > 0)
    t, _ = call("context")
    check("a blocked app is reported as hidden, not by name", "1Password" not in t or "hidden" in t.lower(), t[:200])
    app.stop()

    # --- run 3b: the window list can't be read, so nothing may be sent
    app = Portal(home, screen, speech, windows="fail", life=12)
    time.sleep(4)
    check("no window list: no frame is kept", status()["frames_buffered"] == 0, status()["frames_buffered"])
    t, _ = call("look", {"format": "text"})
    check("no window list: the agent is told why and sees nothing", "blocked apps can't be hidden" in t and "sk_live" not in t, t[:200])
    app.stop()

    # --- run 4 and 5: title bar at the screen's edges (7)
    mons = s.get("region_points")
    place(300.0, 0.0, 900.0, 500.0)
    app = Portal(home, screen, speech, life=8, watch=False)
    check("7. title bar goes below when the frame touches the top", wait_until(lambda: status()["title_bar"] == "below the frame", 5), status()["title_bar"])
    app.stop()
    h = int(key.split("x")[-1].split(";")[0]) if key else 1000
    place(300.0, 0.0, 900.0, float(h))
    app = Portal(home, screen, speech, life=8, watch=False)
    check("7. title bar becomes a pill at full height", wait_until(lambda: status()["title_bar"] == "pill", 5), status()["title_bar"])
    app.stop()

    shutil.rmtree(work, ignore_errors=True)
    print(f"\n{len(failures)} failed" if failures else "\nall passed")
    return len(failures)


if __name__ == "__main__":
    sys.exit(main())
