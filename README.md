# Lily

A small bar at the top of a Linux desktop that you talk to: it types what you say, rewrites it, or proposes a command. It also counts how long you use each app and warns you when you go over your own limit. It is for KDE Plasma on Wayland.

![Lily listening, asking before it runs a command, warning about time spent in Steam, and showing the day's screen time](docs/img/lily.webp)

<sub>Lily's real interface with sample data, opened in a browser to take the picture. On the desktop the bar sits over your other windows.</sub>

## Talk to it

Press `Ctrl+Alt+Space`, click the microphone, speak, and click again. The text goes to the clipboard, and into the window you were using if `ydotool` is installed. English and Telugu can be picked by hand, or it works out the language itself.

Start with one of these words to get something else:

| Say | What happens |
|---|---|
| `/cmd` | Follows your instruction, such as "make this shorter", and gives you the new text |
| `/grill` | Asks up to three questions about your rough idea, then writes it up |
| `/run` | Proposes one shell command. Nothing runs until you click Run, and it is stopped after 20 seconds |
| `/see` | Answers a question about what is on your screen. The desktop asks for permission every time |

## Focus

- **Screen time** per app, for the last 24 hours.
- **A daily limit** for the apps you list. Over the limit, the bar turns red and tells you, at most every five minutes.
- **A score:** 10 points for each day under the limit, minus 4 for each day over, and a streak.
- **A weekly review**, when you ask for it. The AI comments on your week and suggests a new limit, which you can accept.

## What leaves your computer

Speech and text go to [Groq](https://groq.com), which runs the AI models. `/see` also sends a screenshot. The weekly review sends app names and minutes, not window titles.

Screen time, with window titles, stays in a local SQLite file. The Groq key is kept in the system keyring. Recordings are deleted once they are written out.

## Run it

You need Node, Rust, a Groq API key, and the [Tauri packages for Linux](https://v2.tauri.app/start/prerequisites/#linux) plus the development files for GTK Layer Shell and ALSA.

```bash
cd desktopapp
npm ci
npm run tauri dev
```

The bar asks for your Groq key the first time. To run the tests:

```bash
npm run build
cd src-tauri && cargo test --lib
```

## Limits

- **Unfinished: version 0.1.0, desktop only.** There is no phone app and no syncing. `web extension/` is an empty starter project. The three `blueprint` files are early plans, and much of what they describe was never built.
- **It sees apps, not websites.** YouTube in a browser tab counts as the browser.
- **Screen time needs KDE Plasma**, because it runs a small script inside KDE's window manager. If your desktop doesn't give Lily the shortcut, set one yourself that starts Lily again. That shows or hides the bar.

## Licence

GPL-3.0. See [`LICENSE`](LICENSE).
