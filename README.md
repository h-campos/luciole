<p align="center">
  <img src="assets/banner.webp" width="100%" alt="Luciole, small widgets for your Windows desktop. On the right, a column of cards: music, clock, weather and calendar.">
</p>

<p align="center">
  Music, clock, weather, calendar, to-do list, Pomodoro, AI usage and more, right on your desktop.<br>
  Written in Rust to use almost nothing: about 6 MB of memory, and almost no CPU.
</p>

<p align="center">
  <a href="https://github.com/h-campos/luciole/releases/latest/download/Luciole.exe"><img src="assets/download.webp" width="266" alt="Download for Windows"></a>
</p>

<p align="center">
  <sub>Free and open source. Windows 10 and 11, 64-bit. About 1 MB. In English and French.</sub>
</p>

<p align="center">
  <img src="assets/film.webp" width="100%" alt="The presentation film: a firefly flies from card to card and lights them up, then the cards settle on the desktop.">
</p>

<p align="center">
  <sub>Every card in this film is drawn by Luciole itself. <a href="https://github.com/h-campos/luciole/raw/main/assets/film.mp4">Download it in full quality</a> (MP4, 6 MB).</sub>
</p>

## Install

1. Download [**Luciole.exe**](https://github.com/h-campos/luciole/releases/latest/download/Luciole.exe).
2. Open it. It installs itself, without administrator rights, and starts a short introduction.
3. Choose your modules and set them up. You can change everything later.

Windows may say “Windows protected your PC”, because the program is not signed. Click “More info”, then “Run anyway”.

Luciole needs a 64-bit version of Windows 10 or 11. It is tested on Windows 11.

## Modules

| Module | What it shows | What it needs |
|---|---|---|
| Music | Cover, playback and volume, only while something plays | Spotify or another player |
| Clock | Time and date, plus the month when it is wide | Nothing |
| Weather | Current weather and coming rain, plus the next hours when it is wide | Your city |
| Calendar | Your next events | Your Google or Outlook calendar, linked in the settings |
| Notifications | Notifications from the apps and sites you choose, only when there are some | Windows’ permission |
| GitHub | Your contributions over the last 11 weeks, or 26 when it is wide | The [`gh`](https://cli.github.com) tool, signed in |
| AI | What is left of your plans, and what your APIs cost | At least one linked AI, see below |
| Pomodoro * | The minutes left before your next break | Nothing |
| To-do * | Your tasks, to tick off right on the desktop | Nothing |
| Year * | A dot for each day of the year, and the days left before a date you choose | Nothing |
| PC * | Processor and memory use | Nothing |
| Batteries * | The laptop’s battery and those of your Bluetooth devices, only when there are some | Nothing |

\* Off to start with. Turn them on in the introduction, or on their page in the settings.

A module that is off costs nothing: Luciole stops fetching its data.

![Luciole’s twelve cards on a desktop](assets/apercu.webp)

## Everyday use

Luciole’s icon sits near the clock, sometimes behind the `^` arrow. Click it to open its menu, the same one you get by right-clicking a card: the settings, and “Quit Luciole”. To open it again, search for “Luciole” in the Start menu.

**Language.** Luciole follows the language of Windows: French if Windows is in French, English otherwise. You can switch in the settings, on the “General” page.

**Layout.** In the settings, the “Layout” page shows a small version of your screen. Drag the cards where you want them, and pick a corner of the screen. To make a card one or two columns wide, hover over it, or open its module’s page. With the keyboard, `Tab` selects a card and the arrow keys move it.

**Pomodoro.** Click the card to start, pause or resume. After 25 minutes, Luciole tells you and the break starts by itself; the next session waits for your click. Right-click the card to skip a step or start over. The durations are in the settings.

**To-do.** Click a task to tick it off. It leaves the card the next day. The “+” button opens the list, where you can add and remove tasks.

**Updates.** Luciole checks for a new version every two hours and tells you when there is one. It downloads and installs nothing until you click. The version number is at the bottom of the settings menu, and updates start from the “General” page.

**Uninstall.** Windows settings, “Installed apps”, “Luciole”. Everything goes, including your settings, to-do list, calendar links and keys.

### Link a calendar

In Luciole’s settings, open “Calendar” and click “Link”. A guide shows the steps, and Luciole picks up the link as soon as you copy it. The card appears on the desktop once a calendar is linked.

- **Google**: [Google Calendar settings](https://calendar.google.com/calendar/r/settings), your calendar under “Settings for my calendars”, “Integrate calendar”, then “Secret address in iCal format”.
- **Outlook**: [work](https://outlook.office.com/calendar/) or [personal](https://outlook.live.com/calendar/), the gear icon, “Shared calendars”, “Publish a calendar” with all details, then the ICS link.

This link gives access to your calendar, so do not share it. On a work or school account, the administrator may have blocked it.

### Link an AI

In Luciole’s settings, open “AI” and click the ones you use. A guide shows the steps. The card shows the most used limit of each one. Hover over it for the details, and click an AI to open its usage page.

| AI | What it shows | What it needs |
|---|---|---|
| Claude | Session and week | [Claude Code](https://claude.com/claude-code), signed in |
| ChatGPT | Codex limits | [Codex](https://developers.openai.com/codex/cli), signed in |
| Copilot | Monthly quota | The [`gh`](https://cli.github.com) tool, signed in |
| Gemini | Antigravity limits | [Antigravity CLI](https://antigravity.google/docs/cli/install), signed in |
| OpenAI API | Spending this month | An organization [admin key](https://platform.openai.com/settings/organization/admin-keys) |
| Anthropic API | Spending this month | An organization [admin key](https://platform.claude.com/keys/admin-keys) |
| OpenRouter | Share of the key’s limit, or account balance | A [key](https://openrouter.ai/keys) |
| DeepSeek | Account balance | A [key](https://platform.deepseek.com/api_keys) |

For OpenAI and Anthropic, an ordinary key does not give access to spending. An admin key can also manage the organization: Luciole only uses it to read the spending. Copilot’s quota comes from an address that GitHub does not document, so it may change.

## Privacy

There is no account, no advertising and no analytics. Your settings, to-do list, calendar links and keys stay on your PC, in `%LOCALAPPDATA%\Luciole`. Windows encrypts the keys, and only your Windows account can read them back. Luciole only contacts:

- [Open-Meteo](https://open-meteo.com), for the weather and the city search;
- Google or Outlook, with the calendar link you gave;
- GitHub, for your contributions and for updates;
- the AIs you linked, for your usage: through their official tool for a plan, or directly with your key for an API.

Luciole reads the clipboard only to find a calendar link or a key, while its guide is open and until the link or key arrives. It never saves the content of notifications, only the names of the apps and sites.

## For developers

Luciole is written in Rust and draws its own cards, without an embedded browser. The first goal is to use as little as possible: a few MB of memory, a processor that is almost always idle, and a program of about 1 MB. The comments in the code are in French.

```powershell
cargo build --release
target\release\luciole.exe --ici
```

`--ici` runs the program without installing it. Without it, Luciole installs itself in `%LOCALAPPDATA%\Programs\Luciole`. `--silencieux` installs without opening a window, and `--desinstaller` removes everything.

To build without Visual Studio, use the `stable-x86_64-pc-windows-gnullvm` version of Rust. The settings it needs are already in `.cargo/config.toml`.

**Tests.** `cargo test` runs the usual tests. The ones marked `ignore` use the network or the real desktop, and run one at a time. Be careful with `lien`: it replaces the saved calendar links.

**Texts.** Every text is written in both languages, side by side: `t("Bonjour", "Hello")`. The tests draw every page in French and in English, and fail if a text is cut off or overlaps another.

**Tools.**

| File | What it does |
|---|---|
| `outils/mesure.py` | Measures memory and CPU use |
| `outils/film.py` | Makes the film, the banner and the download button again, from `outils/film.rs` |
| `outils/apercu.py` | Makes the picture of the desktop again |
| `outils/icone.py` | Makes the icon again |
| `outils/ailleurs.py` | Runs a trial in an invisible Windows session |
| `outils/toast.ps1` | Sends test notifications |

**Publish a version.** Change the number in `Cargo.toml`, add its section to `CHANGELOG.md`, and push to `main`. GitHub tests, builds and publishes `Luciole.exe`. Installed copies offer it within two hours.

## License

The code is under the [MIT license](LICENSE). The Geist font comes under the OFL license (`assets/geist-OFL.txt`). The logos and names of other apps belong to their owners.
