# Changelog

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
