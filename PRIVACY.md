# Privacy policy for Island

*Last updated: 2 January 2027*

Island is a free, open-source notch for Windows 11. It has no account, no advertising and no telemetry. Its developer
receives no data from the app.

## What stays on your PC

Island reads these on your PC to show them to you, and never sends them anywhere:

- **Notifications:** read from Windows' notification database through a temporary copy, deleted right after each read.
  For the ones you dismiss, Island keeps only their number and arrival time, so they stay dismissed.
- **Clipboard:** recent text and images are kept in memory only and forgotten when you quit. Items that password
  managers mark as private are never read.
- **Screen text:** when you draw a box to copy text, Windows reads it on your PC. The picture is not saved.
- **AI agents:** usage limits and conversation states are read from files that T3 Code, Claude Code and Codex keep on
  your PC. Connected agents leave a short note (agent, folder, time, session log path and the question), deleted once
  answered. If you turn on answering Copilot CLI from the notch, Island also reads its session log and saved
  approvals, to tell whether Copilot would ask at all. Island never touches your accounts or tokens.
- **Media, audio, system stats and downloads:** read through Windows to display and control them.
- **Settings and shelf:** stored in Island's own data folder, removed when you uninstall the Store version.

## What goes online

| Service | Sent | When |
|---|---|---|
| [open-meteo.com](https://open-meteo.com) | The city you type, then its coordinates | Only after you choose a city |
| [lrclib.net](https://lrclib.net) | The title and artist of the song | Only if you turn lyrics on (off by default) |
| GitHub | A request for the latest release | The downloaded version only, once a day; can be turned off. The Store version never does this |

Each service receives your IP address, as with any web request, under its own privacy policy.

## Contact

Open an issue at <https://github.com/snowjug/Island/issues>.
