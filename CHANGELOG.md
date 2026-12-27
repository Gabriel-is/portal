# Changelog

## 0.8.10

- **Spotlights, the new default way agents point things out.** Each thing gets an outline box and the rest of the frame dims. Several at once are numbered and coloured by category, and the card lists the same numbers and colours with what the agent has to say about each, so you can answer "number 2". Closing the card removes the spotlights. Saved screenshots can use them too.
- **Labels are easier to read:** a neutral chip with a dot in the mark's colour, instead of text on a solid colour.
- **Windows: portal's own drawings stay out of what agents see**, as on the Mac (Windows 10 version 2004 or later). On older versions nothing changes, except that spotlights draw their outlines without dimming, so the privacy filter always reads the screen at full brightness.
- A note that arrives under a long checklist scrolls into view, and a new checklist starts at its top.

## 0.8.9

- **A better note card.** The card now fits its text instead of cutting it off, up to 60% of the screen, and then it scrolls. Drag the top row to move it. Drag the right edge, bottom edge or corner to resize it, and double-click the corner to fit the text again. The card stays where you put it as long as the frame doesn't move. Checklists use the same card.
- **Notes can say more.** An agent can give a note a title and a "what to do next" line, and use bold, bullets and paragraphs. Links, images and HTML still show as plain text.
- **Privacy: a blocked heading hides only its own list.** Before, it could black out the whole pane beside it.
- **Arrows in labels** draw as arrows instead of empty boxes.

## 0.8.8

- **Sent to AI log.** A new tab beside Settings keeps a copy of every image and text portal sends to an agent, exactly as sent, so you can check what it saw. It's already filtered, so anything hidden stays hidden, and it lists the tool and which agent asked. It's off until you tick it. It keeps 3 days or 200 MB, and Clear wipes it. An agent can't turn it on or keep it longer without your Allow.

## 0.8.7

- **Copy buttons work and say so.** The Copy button for the Claude Code command in "How it works", and "Copy results" on a checklist, now put the text on the clipboard every time and read "Copied!" for a moment afterwards.

## 0.8.6

- **Portal lives in the menu bar, not the Dock.** On a Mac, portal no longer has a Dock icon, so its note card, marks and other windows can't make the Dock jump while an agent works. The eye in the menu bar shows whether portal is watching, and its menu has Start/Stop watching, Show/Hide the frame, Settings and Quit.
- **"Frosted glass while paused" off really is clear.** Turning it off used to swap the glass for a blue tint. Now the paused frame shows just its border and a small label.
- Marks that have faded out are cleared even when portal isn't watching, so it stops redrawing.

## 0.8.5

- **Marks on screen look like what the agent drew.** Arrows have heads, circles are ellipses, highlights, text and numbered steps show as themselves, and each mark keeps its own colour. Before, an arrow showed as a ring at its tip and a circle as a box, all in one colour.
- **Marks draw themselves in.** Each mark fades in, strokes on over about half a second and fades out at the end, and several marks appear one after another. Portal only redraws quickly while a mark is moving.
- **New `draw` tool.** An agent can put marks on your screen and keep talking, without saving a file. Agents are told to point things out early and often as they explain. `annotate show:true` takes `seconds` too.

## 0.8.4

Fixes from the open-source audit:
- **Blocked apps stay hidden under overlays.** Before, any window in front of a blocked app (including a see-through overlay, such as an annotation or recording tool) put the blocked app's pixels back. Now only normal, fully opaque windows can show over a blocked app.
- **No frame when portal can't tell what's on screen.** If the window list can't be read, portal sends no frame or screenshot, and tells the agent why. It no longer sends the frame unmasked.
- **Agents can change fewer settings.** An agent may change privacy, capture, Listen's phrases, token budgets, screenshot redaction, the title bar and the paused look. Hotkeys, the screenshot folder and expiry, the models and the other UI settings are now yours only, in Settings. An agent can no longer add a hook that runs a command.
- **The Allow prompt shows the whole request.** Every change an agent asks for is listed in full, one per line, beside the title bar, so a harmless first item can't hide the rest.
- README: what portal stores and sends (disk, network, the mic while you're dark), and a safer way to connect from another machine. The Claude Code plugin now connects through `portal stdio`.

## 0.8.3

- **Faster on big screens.** On a Retina or ultrawide frame, portal now skips re-reading parts of the screen that haven't changed, and no longer reads one band of the screen twice. A new full frame takes about a third less time, and a frame where you've only typed takes about a quarter of the time. The same secrets are hidden as before (checked against the old method). The kept copies of recent frames live in memory only and are dropped when you pause or go dark.
- **An automated test round.** `python3 -I tests/e2e.py` runs most of the release checklist against a throwaway copy of portal that sees stand-in screens. It never captures your real screen. tests/E2E.md lists what still needs eyes.

## 0.8.2

- **Now AGPL-3.0.** portal is open source under the GNU Affero GPL v3, and the README walks a newcomer through building it.
- **Safer access token.** On Windows the token now comes from the OS's secure random source, like on macOS. An older token file that other users could read is locked down to you alone, and so is the settings file.
- **Stricter connections.** The access token is checked in constant time, and oversized requests are refused rather than read into memory.
- **Lighter while you type.** Watching re-checks which window is focused at most every 0.3 s instead of every 0.1 s. The check that blacks out password managers still runs fresh for every frame.

## 0.8.1

- **Watching can't freeze silently.** If a macOS screen capture call gets stuck, portal now gives up on it after 4 seconds, says so in the title bar, and keeps going instead of freezing with no sign.
- **Speech models are checked.** A downloaded speech model must match its published checksum, or it isn't kept. A model already on disk is checked once the next time Listen starts, and a bad one is removed so you can download it again.
- **Mic level in Settings.** While listening, Settings → Listen shows a live mic level, so you can tell portal is hearing you.

## 0.8.0

- **Portal works when something happens, not on a clock.** By default it now keeps a frame when you click, type or scroll in the frame, switch apps there, or the frame visibly changes, and otherwise does one cheap check a second with no text reading. The title bar says "watching · idle" while nothing is happening. Settings → Capture: when something happens, all the time, or on each click; pick what counts and how much must change. Your agent asking counts too.
- **The frame reaches every screen edge.** Push the frame against the top of the screen and its title bar moves below it, so the capture area starts right at the top. Make it full height and the bar becomes a small floating pill that folds to "portal · watching" until your pointer reaches it.
- **Place menu.** Snap the frame to a half, a quarter, the centre, the whole screen or the next display. Choose where the title bar goes, and on Mac whether portal shows on every Space.
- **Portal remembers where you put it,** for each monitor setup.
- **Event hooks.** Run a command or send to a local address when you take a screenshot, tick a checklist, go private, finish a burst of activity or switch apps. A small, cheap watcher can then decide what's worth waking your main agent for. Adding a hook needs your OK on screen; hooks only send to this computer.
- **No blank frames.** A frame that's one flat colour is never sent; portal says why instead.

## 0.7.1

- **"Go dark" works mid-sentence.** Portal used to wait until you paused before checking for the phrase, which could take several seconds while you kept talking. It now checks while you're still speaking and goes dark within about a second.
- **"Portal, I'm back" is caught more often.** The speech model often writes "portal" as "porter", "portals" or "port all"; those count now. A bare "I'm back" still does nothing.
- **A hint when it nearly heard you.** If you said something close to "portal, I'm back" but portal wasn't sure, it tells you to say it again instead of staying quiet.

## 0.7.0

- **Portal can listen.** Turn Listen on with Ctrl+Option+Cmd+L or in Settings → Listen, and your agent can read what you said in the last few minutes. Speech becomes text on your Mac (a one-time 148 MB model download you approve); audio is never saved, and text is kept in memory only, with secrets scrubbed. Listening starts off every time portal opens, and only you can turn it on.
- **Say "portal, go dark".** Watching and listening stop at once, what you said in the moments before is dropped, and your agent only hears "user went private". Say "portal, I'm back" (or press Watch or Listen) to return. "Don't listen" and "don't watch" turn off just one. If portal isn't sure it heard the phrase, it goes dark anyway. Change the phrases in Settings.
- **Spoken secrets are hidden.** Anything after "my password is", "the PIN's", "API key:" and the like is replaced with [REDACTED] before your agent sees it.

## 0.6.0

- **No more frozen portal after minimising.** A shortcut pressed while portal is minimised now brings it back first, so watching or a screenshot never starts out of sight. Restoring redraws right away.
- **Paused portal can stay out of the way.** Settings → While paused: full frame, thin border, or hidden. With thin border or hidden, clicks pass through the paused frame and its title bar appears when your pointer reaches it.
- **Frame it follows the window.** After Frame it, the frame moves and resizes with that window until you drag the frame yourself.
- **Tighter hides.** When OCR is sure, only the secret itself is blacked out, not the whole line. A bar stops at its own window's edge or the next text column, so it no longer runs over the app next door.
- **See why something was hidden.** Testing mode outlines each hidden area with the rule that hid it (pattern, entropy, mixed-token, card, low-confidence, title-word, blocked-app). Normal mode just shows "● 3 hidden" by the watch light. Switch with Ctrl+Option+Cmd+O or by clicking the count. Your agent is told the same rules.
- **Watch a Rex pane.** Windows → Rex panes: tick a terminal pane and your agent reads its text instead of a picture. A fraction of the tokens, secrets scrubbed from the text, and it works while the pane is covered.

## 0.5.5

- **Copy button is back in reach.** In How it works, the Connect an agent command no longer runs off the right edge: Copy sits next to the label and the command wraps underneath.

## 0.5.4

- **Allow and Deny are easier to hit.** Wider buttons that don't wrap, with space between them so you don't click the wrong one.

## 0.5.3

- **Screenshot copying is reliable on Mac.** Ctrl+Option+Enter now really puts the file path on your clipboard, and Option+Enter puts the image there, written straight to the macOS clipboard.

## 0.5.2

- **Unredacted screenshots stay private.** Shift-screenshots now go to a private folder (screenshots/private, only your user can open it), are never listed to agents, and are deleted after a day. Before, an agent asking for recent screenshots could see one listed.

## 0.5.1

- **Blocked words hide text anywhere, not just window titles.** Any line in the frame containing a blocked title word (like a work account's name) is blacked out, along with the list right under it. A work section in a personal window's sidebar stays private.

## 0.5.0

- **Portal a window.** The Windows button lists your windows. Tick any to let your agent see them even when they're covered, or Frame it to snap the frame around one.
- **See what Claude can't.** Hidden areas get an orange outline inside the frame, the status bar counts them, and a failed capture dims the frame with the reason.
- **Portal stays out of the picture.** The checklist card, the picker and those outlines are never captured, even inside a full-screen frame.
- **Errs on the side of hiding.** Long mixed-case keys are hidden even when they're too small to read cleanly, and text after a hidden part is dropped. Taller black bars.
- **Shift for an unredacted screenshot.** Hold Shift as you let go. It's yours only: agents are never told about it.
- **Your screen stays yours.** Each user on the Mac gets their own port and a private access token, so a work account's agents can't see a personal screen, or the other way round. Connect with `portal connect`.
- **Easier-to-grab card.** A real grab bar with a hand cursor.
- **Fixes.** `look` no longer hangs through `portal stdio` (large replies arrived broken, and requests queued behind long waits). Normal names like `aarch64-unknown-linux-gnu` aren't hidden anymore. `status` reports the app and bridge versions.

## 0.4.0

- **Screenshots.** Alt+Enter freezes the screen; drag a box and it's saved and copied. Ctrl+Alt+Enter copies just the file path instead.
- **Your folder, your rules.** Pick the folder, PNG or JPG, the shortcuts, and how many days to keep screenshots. Only portal's own files are ever deleted.
- **Private by default.** Screenshots hide secrets and blocked apps, like the live frame does.
- **Token meter.** The running token estimate sits in the title bar and fills toward your budget. `portal usage` puts it in a terminal or Claude Code status line.
- **Stronger secret hiding.** A line with a secret is now blacked out to the edge of the frame, even when OCR only sees part of it. Better at JWTs, Slack tokens misread by OCR, bare base64 keys, and card numbers; fewer false alarms on long file paths.
- **Checklists from your agent.** Test steps appear in a card beside the frame. Tick them yourself, or let the agent tick them as it watches; your ticks win. Copy results in one click.
- **Your agent can mark up screenshots.** Boxes, arrows, numbered steps, highlights and blur, saved as a new file.
- **Built for orchestrators.** An agent can wait for what you do (screenshots, ticks) and route it to the right session.
- **Agents can find them.** Ask "look at my last screenshot" and your agent gets the path.

## 0.3.0

- **Your own shortcuts.** Set the Watch/Pause and Show/Hide hotkeys in Settings: click a shortcut and press the keys you want.
- **Show/hide hotkey.** Hide the frame in one keystroke. Hiding also pauses capture, so nothing is watched while the frame isn't on screen.
- **Settings, How it works, What's new.** All in the frame itself while it's paused.
- **Light mode.** Dark stays the default; the toggle remembers your choice.
- **Updates.** portal checks for a new version once a day and tells you in the title bar. You can turn that off.

## 0.2.0

- Renamed to **portal**.
- **Privacy filtering on your machine.** Blocked apps are blacked out, and on-device OCR hides anything that looks like a secret before a frame is stored.
- **Your OK for anything looser.** If an agent wants to unblock an app or turn off redaction, you'll see Allow / Deny in the title bar.
- **Token estimates and budgets.** See what each look costs, cap image size, set a budget.
- **Text mode.** Send the words on screen instead of an image: far fewer tokens, and it works with text-only models.
- **Move and resize while watching.** The title bar and edges stay clickable; clicks inside pass through to your apps.
- **Works with any MCP client.** `portal stdio` serves apps that only speak stdio, including many local-model apps.

## 0.1.0

- First version: frame part of your screen and let an agent look, replay recent changes, and point at things.
