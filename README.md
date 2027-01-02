<a id="readme-top"></a>

<div align="center">

<img src="docs/assets/banner.svg" alt="Island: your AI agents, your music and your PC, in one piece of liquid glass. A notch at the top of the screen shows a bubble for each agent, and a Claude Code request is answered with one click on Allow." width="100%">

<br>

### Glance up &nbsp;→&nbsp; see who needs you &nbsp;→&nbsp; press Allow &nbsp;→&nbsp; stay in flow

**Your AI agents, your music and your PC, in one piece of liquid glass.**<br>
A native Windows 11 notch, written in Rust, that tells you when your coding agents need you, lets you answer Claude Code, Codex and Copilot CLI without switching windows, and keeps media, system stats, notifications and clipboard one hover away.

<br>

<a href="https://github.com/snowjug/Island/releases/latest/download/Island.zip"><img alt="Download for Windows 11" src="https://img.shields.io/badge/DOWNLOAD-FOR_WINDOWS_11-9EC0FF?style=for-the-badge&labelColor=0B1020"></a>
<a href="#watch"><img alt="Watch the 47 second demo" src="https://img.shields.io/badge/WATCH-THE_47_SECOND_DEMO-FF847A?style=for-the-badge&labelColor=0B1020&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik04IDV2MTRsMTEtN3oiLz48L3N2Zz4%3D"></a>
<a href="https://github.com/snowjug/Island/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/snowjug/Island?style=for-the-badge&label=RELEASE&color=8CE0BA&labelColor=0B1020"></a>
<a href="https://github.com/snowjug/Island/actions/workflows/windows.yml"><img alt="Windows CI status" src="https://img.shields.io/github/actions/workflow/status/snowjug/Island/windows.yml?branch=main&style=for-the-badge&label=WINDOWS_CI&labelColor=0B1020"></a>
<img alt="License: MIT" src="https://img.shields.io/badge/LICENSE-MIT-C6B2FF?style=for-the-badge&labelColor=0B1020">
<img alt="No telemetry" src="https://img.shields.io/badge/TELEMETRY-NONE-FFC880?style=for-the-badge&labelColor=0B1020">

<br><br>

<img alt="Claude Code" src="https://img.shields.io/badge/Claude_Code-answer_from_the_notch-D97757?style=flat-square">
<img alt="Codex" src="https://img.shields.io/badge/Codex-CLI_and_app-10A37F?style=flat-square">
<img alt="Antigravity CLI" src="https://img.shields.io/badge/Antigravity-CLI-4285F4?style=flat-square">
<img alt="Gemini CLI" src="https://img.shields.io/badge/Gemini-CLI-8E75B2?style=flat-square&logo=googlegemini&logoColor=white">
<img alt="GitHub Copilot CLI" src="https://img.shields.io/badge/Copilot-CLI-000000?style=flat-square&logo=githubcopilot&logoColor=white">
<img alt="OpenCode" src="https://img.shields.io/badge/OpenCode-plugin-334155?style=flat-square">
<img alt="Kilo Code CLI" src="https://img.shields.io/badge/Kilo_Code-CLI-F59E0B?style=flat-square">
<img alt="Qwen Code" src="https://img.shields.io/badge/Qwen-Code-615CED?style=flat-square">
<img alt="T3 Code" src="https://img.shields.io/badge/T3_Code-every_chat-DB2777?style=flat-square">

<br>

<img alt="Rust 2021" src="https://img.shields.io/badge/Rust-2021-000000?style=flat-square&logo=rust&logoColor=white">
<img alt="Direct3D 11" src="https://img.shields.io/badge/Direct3D_11-liquid_glass-0078D4?style=flat-square">
<img alt="Direct2D and DirectWrite" src="https://img.shields.io/badge/Direct2D_%2B_DirectWrite-content-0078D4?style=flat-square">
<img alt="HLSL" src="https://img.shields.io/badge/HLSL-single_pass_shader-5C2D91?style=flat-square">
<img alt="WinRT" src="https://img.shields.io/badge/WinRT-media_%2B_OCR-0F6CBD?style=flat-square">
<img alt="GitHub Actions" src="https://img.shields.io/badge/GitHub_Actions-test_%2B_package-2088FF?style=flat-square&logo=githubactions&logoColor=white">

<br><br>

[Overview](#overview) &nbsp;·&nbsp; [Watch](#watch) &nbsp;·&nbsp; [Problem](#problem) &nbsp;·&nbsp; [Agents](#agents) &nbsp;·&nbsp; [Tour](#tour) &nbsp;·&nbsp; [Architecture](#architecture) &nbsp;·&nbsp; [Answering](#answering) &nbsp;·&nbsp; [Using it](#using) &nbsp;·&nbsp; [Install](#install) &nbsp;·&nbsp; [Privacy](#privacy) &nbsp;·&nbsp; [Tech stack](#tech-stack) &nbsp;·&nbsp; [Code map](#code-map) &nbsp;·&nbsp; [Credits](#credits)

</div>

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="overview"></a>

## ✨ Overview

**Island** is a notch for Windows 11 that stays out of your way until you need it. Resting at the top of the screen, it shows the time and whatever numbers you picked. When an AI agent needs you, it lights up. Rest the mouse on it and it opens into a full panel (agents, media, controls, system, notifications, clipboard and timer), drawn on live glass that bends whatever is behind it.

> *Stop checking on your agents. Let them tap you on the shoulder.*

<div align="center">

| 🤖 **8 agents** | ✋ **1 click** | 📦 **~3 MB** | 🔒 **0 accounts** | 🧪 **204 tests** |
|:---:|:---:|:---:|:---:|:---:|
| in the terminal,<br>plus every chat in T3 Code | to Allow or Deny<br>what an agent asks | one exe,<br>no installer | no sign-in,<br>no telemetry | passing on Windows<br>in GitHub Actions |

</div>

### Island vs. checking by hand

| | Tabbing between windows | **With Island** |
|---|---|---|
| **Who needs me?** | Alt-tab through every terminal | That agent's bubble turns amber with a **?** and the notch glows |
| **Approving a command** | Find the window, read, type | Read it in full on the notch, press **Allow** or **Deny** (Claude Code, Codex, Copilot CLI) |
| **Who has finished?** | Open each chat to see | A green dot stays until you open that chat (T3 Code) |
| **How much limit is left?** | Open each tool's usage view | Session and weekly limits in the pill |
| **Getting back there** | Hunt for the right tab | One click brings the window forward, on the right Windows Terminal tab |

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="watch"></a>

## 🎥 Watch: Island in 47 seconds

<div align="center">

<a href="https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4"><img src="docs/demo.webp" alt="Island demo: a bubble for each AI agent, answering Claude from the notch, then the panel, music and notifications" width="860"></a>

<br>

<sub>Click to play the 1600×900, 60 fps video (no sound). Every frame is drawn by the app itself, with made-up data. <a href="docs/demo.mp4?raw=true">Download the MP4</a>.</sub>

</div>

<br>

| Time | Chapter | What you will see |
|:---:|---|---|
| [0:00](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=0) | **The notch** | A liquid glass notch for Windows 11 |
| [0:03](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=3.4) | **A bubble for each agent** | Claude, Codex and Gemini side by side: point at one to see what it is doing |
| [0:07](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=7.3) | **Done** | A green dot that stays until you open that chat |
| [0:12](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=11.6) | **It needs your OK** | Read the command and answer right there |
| [0:16](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=16.2) | **It has a question** | Pick an answer and keep going |
| [0:20](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=20.3) | **One click** | And you are in that chat |
| [0:24](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=24.3) | **Home** | What you picked for the pill, in large |
| [0:27](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=27.2) | **AI limits** | How much is left, session and week |
| [0:30](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=29.9) | **Controls** | Volume, mixer, mic, copy text from the screen |
| [0:33](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=33.3) | **System** | Temperatures, load and the busiest programs |
| [0:36](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=36.4) | **Now playing** | With lyrics in time, if you want them |
| [0:41](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=40.7) | **Notifications** | They drop down from the notch |
| [0:44](https://cdn.jsdelivr.net/gh/snowjug/Island@main/docs/demo.mp4#t=43.9) | **Outro** | Free and open source |

<details>
<summary><b>Make it yourself</b> (the video is code: the app renders its own frames off screen)</summary>

<br>

```powershell
cargo build --profile veloce --features banco
python docs/demo.py     # writes docs/demo.mp4 and docs/demo.webp; needs numpy, pillow and ffmpeg
```

[`docs/promo.py`](docs/promo.py) renders the phone-framed clips for social posts the same way.

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="problem"></a>

## 🎯 The problem

Running several coding agents is fast, until one of them quietly stops to ask a question.

| Why agent work stalls | What Island does about it |
|---|---|
| An agent waits for permission while you work elsewhere | The notch glows amber and, after a minute, says how long it has been waiting |
| Several agents run at once and you lose track | One bubble per agent, with its own logo and state |
| Switching windows just to say "yes" breaks focus | **Allow**, **Deny** or a ready answer, right on the notch |
| A usage limit hits in the middle of a task | Session and weekly limits, visible before you run out |
| Volume, notifications, temperatures and clipboard live in different places | One pill at the top of the screen |

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="agents"></a>

## 🤖 Meet your agents

<div align="center">
<img src="docs/bubbles.png" alt="Bubbles next to the pill: one agent working, one finished, one waiting for you" width="100%">
</div>

Each agent gets a bubble right next to the pill:

| The bubble | Means |
|---|---|
| 🔵 A ring going round | It is working |
| 🟠 Amber, with a **?** | It stopped and needs you. The whole notch glows until you answer |
| 🟢 A green dot | It is done and you haven't opened that chat yet |
| 🔴 A red dot | It stopped with an error |

Point at a bubble to see which chat it is and for how long; click it to go there. An optional shortcut jumps to the agent that needs you, then to the next one.

<div align="center">
<img src="docs/answer.png" alt="Answering Claude from the notch: Allow or Deny a command, or pick an answer" width="100%">
</div>

### Who works with what

| Agent | Waiting alert | Answer from the notch | How it connects (paths under your user folder) |
|---|:---:|:---:|---|
| **Claude Code** | ✅ | ✅ | hook in `.claude\settings.json` |
| **Codex** (terminal and app) | ✅ | ✅ opt-in | hook in `.codex\hooks.json`, approved once with `/hooks` |
| **Antigravity CLI** | ✅ | | reads the terminal's title; on by default, changes nothing |
| **Gemini CLI** | ✅ | | hook in `.gemini\settings.json` |
| **Copilot CLI** | ✅ | ✅ opt-in | `.copilot\hooks\island-notch.json` |
| **OpenCode** | ✅ | | `.config\opencode\plugin\island-notch.js` |
| **Kilo Code CLI** | ✅ | | `.config\kilo\plugin\island-notch.js` |
| **Qwen Code** | ✅ | | hook in `.qwen\settings.json` |
| **[T3 Code](https://github.com/pingdotgg/t3code)** (every agent in it) | ✅ plus working, done, error | ✅ Claude chats, with Claude Code connected | reads T3 Code's database; works right away |

The **working**, **done** and **error** states come from T3 Code. Agents in a plain terminal show up when they need you.

> [!IMPORTANT]
> Terminal agents start **off** (except Antigravity). Switch them on in *Settings → Alerts → Agents in the terminal*. Island then adds a hook to that agent's own configuration, keeps a `.before-island` copy of an existing settings file before editing it, and removes the hook when you switch it off. A file it can't read is left alone. Connections made by LiquidNotch move over on their own. Agents running inside WSL can't be connected.

<details>
<summary><b>Agent-specific details</b></summary>

<br>

- **Claude Code** asks in the notch and in its own window at the same time: answer wherever you like. Sessions already open when you connect it (or update) need a restart.
- **Codex** doesn't show its own question while the notch waits, so *Answer Codex too* starts off. It hands the question back after 25 seconds, or as soon as you switch to Codex.
- **Copilot CLI** works the same way, so *Answer Copilot too* also starts off. It hands the question back after a minute, or as soon as you switch to its terminal. It stays out of the way in allow-all and autopilot sessions and for things Copilot does without asking, and moving or deleting Island never blocks Copilot.
- Most agents don't say when you've answered, so the notch works it out from the session log. After you approve a long command, the light can take about five seconds to go out.
- The config folders follow `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `COPILOT_HOME` and `XDG_CONFIG_HOME` when they are set.

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="tour"></a>

## 🖥️ A tour of the notch

<div align="center">

<img src="docs/pill.png" alt="The pill in different states" width="100%">
<sub><b>The pill.</b> Up to four things next to the clock, in your order: temperatures or load, RAM, VRAM, GPU watts, network, weather, date, AI usage.</sub>

<br><br>

<img src="docs/home.png" alt="Home, the first page of the panel" width="100%">
<sub><b>Home.</b> The same picks in large, with graphs, plus the song that's playing. Click a card for more.</sub>

<br><br>

<table>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/controls.png" alt="Controls page" width="100%">
<br><sub><b>Controls.</b> Volume, mic level, audio output, per-app mixer, night light, do not disturb, stay awake, screenshots and copy text from the screen.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/media.png" alt="Media page with lyrics" width="100%">
<br><sub><b>Media.</b> Anything Windows can see, plus VLC: Spotify, browsers, players. Optional lyrics in time with the music.</sub>
</td>
</tr>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/system.png" alt="System page" width="100%">
<br><sub><b>System.</b> CPU, GPU, RAM, VRAM and network at a glance.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/programs.png" alt="Programs using the most resources" width="100%">
<br><sub><b>Programs.</b> What is using the most, and a way to close it.</sub>
</td>
</tr>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/notifications.png" alt="Notifications grouped by app" width="100%">
<br><sub><b>Notifications.</b> Grouped by app. Click to open, drag sideways to throw away.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/clipboard.png" alt="Clipboard history" width="100%">
<br><sub><b>Clipboard.</b> Your last copies, text and images, kept in memory only.</sub>
</td>
</tr>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/timer.png" alt="Timer page" width="100%">
<br><sub><b>Timer.</b> Turn the ring, or type <code>20 pizza</code> or <code>18:30 call</code> and press Enter.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/agents.png" alt="AI agents page with usage limits" width="100%">
<br><sub><b>AI agents.</b> Session and weekly limits for Claude Code and Codex, plus everything you use in T3 Code.</sub>
</td>
</tr>
<tr>
<td colspan="2" align="center" valign="top">
<img src="docs/settings.png" alt="Settings window" width="80%">
<br><sub><b>Settings.</b> Start from <i>Essential</i> or <i>Complete</i>, then switch single things on and off. Searchable.</sub>
</td>
</tr>
</table>

</div>

### Also in the notch

| | |
|---|---|
| 🔔 **Live alerts** | New track, headphones and controllers, USB drives, finished downloads, mic or webcam in use, screenshots |
| ⬇️ **Downloads** | A bubble while files come down. Point for size and speed, click to find the file |
| 🗂️ **Shelf** | Drag files onto the notch and take them back when you need them |
| 🔎 **Copy text from anything** | Draw a box on the screen; Windows reads the text on your PC |
| 🎮 **Games** | Hides in full screen. Press the Windows key and move to the notch, or press `Ctrl+Alt+N`. After a game: playtime and peak temperatures |
| 🔋 **Laptops** | Battery level, charger alerts and an optional automatic power saver |
| 🖥️ **Multiple monitors** | Pick a screen, or let the notch follow the mouse |
| 📏 **Your size** | Pill and panel are sized separately |
| 🌍 **Languages** | English and Italian |

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="architecture"></a>

## 🏗️ Architecture

One native process with no UI framework. Background threads collect state into a shared `AppData`, the UI thread animates it with springs, Direct2D draws the content and a single-pass HLSL shader makes the glass.

Stroke colours: 🟠 agents &nbsp;·&nbsp; 🔵 app core &nbsp;·&nbsp; 🟣 state &nbsp;·&nbsp; 🟢 rendering

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 24, "rankSpacing": 40, "padding": 10}}}%%
flowchart TD
    CLI["Terminal agents<br/>Claude Code, Codex, Gemini..."]
    AG["Antigravity CLI"]
    T3["T3 Code database<br/>and usage files"]
    WIN["Windows<br/>media, audio, notifications,<br/>GPU and CPU, clipboard"]
    NET["open-meteo, lrclib,<br/>GitHub releases"]

    CLI -->|"Island.exe --agente"| NOTE[("Note files")]
    NOTE --> ATT["attese.rs"]
    AG -->|"window title"| ATT
    T3 -->|"read only"| T3R["t3.rs, agenti.rs"]
    WIN --> BG["Background workers<br/>monitors.rs and friends"]
    NET -.-> BG

    ATT --> DATA[("AppData<br/>shared state")]
    T3R --> DATA
    BG --> DATA

    DATA --> ANIM["animation.rs<br/>spring motion"]
    ANIM --> DRAW["renderer.rs, pannelli.rs<br/>Direct2D + DirectWrite"]
    CAP["backdrop.rs<br/>DXGI Desktop Duplication"] --> GLASS["vetro.hlsl<br/>liquid glass shader"]
    DRAW --> GLASS
    GLASS --> SCREEN["The notch on screen<br/>UpdateLayeredWindow"]
    SCREEN -->|"your clicks"| MAIN["main.rs<br/>commands and replies"]

    classDef agent fill:#0B1020,stroke:#FFC880,color:#F1F5F9,stroke-width:1.5px
    classDef core fill:#0B1020,stroke:#9EC0FF,color:#F1F5F9,stroke-width:1.5px
    classDef state fill:#1D1838,stroke:#C6B2FF,color:#F1F5F9,stroke-width:1.5px
    classDef draw fill:#10302A,stroke:#8CE0BA,color:#F1F5F9,stroke-width:1.5px

    class CLI,AG,T3 agent
    class WIN,NET,ATT,T3R,BG,MAIN core
    class NOTE,DATA state
    class ANIM,DRAW,CAP,GLASS,SCREEN draw
    linkStyle default stroke:#64748B,stroke-width:1.6px
```

### Design principles

| | Principle | In practice |
|:---:|---|---|
| ✅ | **Say yes only to what you can read** | File changes show the removed and added lines. Anything too long or too wide for the card, right-to-left or hidden characters, plans, multi-select or multiple questions send you to the chat |
| ✋ | **Never decides on its own** | The only answers are the buttons you press. Answer elsewhere and the hook says nothing |
| 👀 | **Read only where it can be** | T3 Code's database, agents' usage files and session logs are only read |
| 🔌 | **Opt-in, reversible hooks** | Off by default, with a backup, removed when switched off |
| 🪶 | **Light when idle** | The glass does no work while the area behind it is unchanged; the program list is only read while you're looking |
| 🎞️ | **Smooth in the background** | Frames go out through `UpdateLayeredWindow`, because some NVIDIA drivers cap background swap chains at 30 fps |
| 🛟 | **Hard to break** | A damaged settings file is set aside, and a failed update puts the previous version back |

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="answering"></a>

## 🔁 How answering from the notch works

| ① Ask | ② Note | ③ Light up | ④ You press | ⑤ Continue |
|:---:|:---:|:---:|:---:|:---:|
| Claude Code fires its `PermissionRequest` hook | Island writes down what it asks | The bubble turns amber and the notch shows the command or the changed lines | **Allow**, **Deny** or an answer | The hook prints your decision and Claude carries on |

```mermaid
%%{init: {"sequence": {"mirrorActors": false, "actorMargin": 40, "messageFontSize": 13, "noteFontSize": 13}}}%%
sequenceDiagram
  autonumber
  participant C as Claude Code
  participant H as Hook
  participant F as Note file
  participant N as Notch
  actor U as You

  C->>H: PermissionRequest (JSON on stdin)
  H->>F: Write what it asks
  N->>F: Read the note
  N-->>U: Glow and show the full request
  alt You answer on the notch
    U->>N: Allow, Deny or an answer
    N->>F: Write the reply
    H->>F: Pick it up
    H-->>C: Decision (JSON on stdout)
  else You answer in the terminal
    N->>F: Session moved on, remove the note
    H-->>C: Exit silently
  end
```

The hook is `Island.exe --agente`: the same executable, started by the agent. It never opens a second notch, and if nobody could see the question (`claude -p`) it doesn't keep the agent waiting. Codex and Copilot CLI work the same way, except that they wait for the hook before asking in their own window.

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="using"></a>

## ⌨️ Using it

| Do this | To |
|---|---|
| Rest the mouse on it, or click | Open the panel |
| Point at a bubble | See what it is |
| Click a bubble or an alert | Go straight there |
| Click the bell, the time or the date | See notifications |
| Scroll on it | Change the volume |
| Drag a file onto it | Put it on the shelf |
| Drag a notification sideways | Throw it away |
| Drag the timer's ring | Set the minutes |
| Right-click it or its icon near the clock | Settings, hide, keep open, quit |
| Click the icon near the clock | Open the settings, or bring a hidden notch back |
| Open `Island.exe` again | Open the settings |

Just passing over it doesn't open it, so you can reach a bubble or an alert without the panel getting in the way.

**Global shortcuts** (pick one per action in *Settings → General*; off until you do):

| Shortcut | Action |
|---|---|
| `Ctrl+Alt+N` or `Win+Alt+N` | Open the panel |
| `Ctrl+Alt+M` or `Win+Alt+J` | Notifications |
| `Ctrl+Alt+T` or `Win+Alt+C` | Copy text from the screen |
| `Ctrl+Alt+V` or `Win+Alt+V` | Mute the microphone |
| `Ctrl+Alt+A` or `Win+Alt+A` | Go to the agent that needs you |

Over a full-screen game, `Ctrl+Alt+N` works out of the box (*Settings → Games*). Over a video, push the pointer to the top center.

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="install"></a>

## 🚀 Install

1. Download [**Island.zip**](https://github.com/snowjug/Island/releases/latest/download/Island.zip) and **extract it** somewhere permanent. Don't run it from inside the zip.
2. Open `Island.exe`. A short welcome page helps you set it up.

Coming from LiquidNotch? Quit it first: Island takes over its settings and agent connections.

> [!TIP]
> The build isn't code-signed yet, so Windows may say *"Windows protected your PC"*. Choose **More info**, then **Run anyway**, or [build it yourself](#build). A work PC may block unsigned apps altogether: that's your organisation's rule, so ask IT rather than working around it.

**Requirements:** 64-bit Windows 11, the only version it has been tested on. No installer, runtime or admin rights.

| Optional | Adds |
|---|---|
| NVIDIA graphics card | GPU temperature, load, VRAM and watts |
| [MSI Afterburner](https://www.msi.com/Landing/afterburner) running | CPU temperature (without it you see CPU load) |
| [T3 Code](https://github.com/pingdotgg/t3code) | Every chat's state and limits |

**Updates.** The app checks this repository's releases once a day and tells you when a new version is out. *Update* in *Settings → About* downloads it, verifies the SHA-256 GitHub publishes, swaps the file and restarts. If the new version doesn't come up, the old one puts itself back.

**Uninstall.** Switch off your agent connections and *Start with Windows*, quit, then delete the exe, `%LOCALAPPDATA%\IslandNotch` and `%TEMP%\IslandNotch`.

<a id="build"></a>

### Build from source

You need [Rust](https://rustup.rs) with the **MSVC** toolchain and the Visual Studio C++ Build Tools.

```powershell
git clone https://github.com/snowjug/Island.git
cd Island
cargo build --release      # target\release\island.exe
cargo test --locked        # what CI runs
.\condividi.ps1            # the release zip, on your Desktop
.\store.ps1                # the Microsoft Store package, in target\store
```

If your default toolchain is GNU, use `cargo +stable-x86_64-pc-windows-msvc build --release`. Publishing to the Store: [docs/STORE.md](docs/STORE.md).

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="privacy"></a>

## 🔒 Privacy

No account, no telemetry ([privacy policy](PRIVACY.md)). Island goes online for three things only:

| Goes to | For | By default |
|---|---|---|
| [open-meteo.com](https://open-meteo.com) | Weather | Only after you pick a city |
| [lrclib.net](https://lrclib.net) | Lyrics (sends the song's title and artist) | **Off** |
| GitHub | A daily look for new versions; downloads only when you click | On, can be turned off |

**What stays on your PC**

- **Clipboard history** is kept in memory and gone when you quit. Items a password manager marks as private are never read.
- **AI limits** are read from files T3 Code, Claude Code and Codex already keep. Your accounts and tokens are never touched.
- **Agent notes** hold which agent, folder, time, session log path and the question, and are deleted once answered. Of the log, only its size is read. With *Answer Copilot too* on, Island also reads Copilot's session log and saved approvals, to tell whether it would ask at all.
- **T3 Code**'s database is only read.
- **Screen text** is read by Windows; the picture is never saved or sent.
- **Notifications** are read from a temporary copy of Windows' notification database, deleted right after each read.
- **Downloads bubble** looks only at names and sizes in your Downloads folder.

### Good to know

- It can't draw over games in *exclusive* full screen. Use borderless mode.
- The live glass costs a little GPU and CPU when things move behind it. You can turn it off in *Performance*.
- The monitor picker was built on a single-screen PC. If something looks off, open an issue.

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="tech-stack"></a>

## 🧱 Tech stack

| Technology | Purpose |
|---|---|
| **Rust 2021** | The whole app, shipped as one executable |
| **[windows-rs](https://github.com/microsoft/windows-rs)** | Win32 and WinRT bindings |
| **Direct2D + DirectWrite** | Panels, text and icons |
| **Direct3D 11 + HLSL** | The liquid glass shader |
| **DXGI Desktop Duplication** | Live backdrop behind the notch |
| **WinRT** | Media sessions and on-device text recognition |
| **Core Audio** | Volume, per-app mixer, microphone |
| **winsqlite3** (built into Windows) | Reading notifications and T3 Code's database |
| **NVML · MSI Afterburner** | GPU and CPU temperatures |
| **serde · ureq · ring · flate2** | Settings, HTTP, SHA-256 checks and unpacking updates |
| **GitHub Actions** | Tests, release zip, draft releases and the Store package, installed and checked |

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="code-map"></a>

## 🗺️ Code map

Names and comments in the source are in Italian. This is the translation.

<details>
<summary><b>What each file in <code>src/</code> does</b></summary>

<br>

| Area | File | What lives there |
|---|---|---|
| **App** | `main.rs` | Window, message loop, mouse and keyboard |
| | `state.rs` · `config.rs` | Shared state and settings |
| | `monitors.rs` | Starts the background workers, hardware stats and weather |
| **Agents** | `attese.rs` *(waits)* | Terminal agent hooks and answers |
| | `copilot.rs` | When Copilot CLI would ask at all |
| | `richiesta.rs` *(request)* | What an agent asks and how it is answered |
| | `t3.rs` | T3 Code chats |
| | `agenti.rs` *(agents)* | Usage limits |
| **Drawing** | `animation.rs` | Spring motion and morphing |
| | `renderer.rs` · `gpu.rs` | Graphics devices and frame composition |
| | `pannelli.rs` *(panels)* | What's drawn inside the notch |
| | `vetro.hlsl` *(glass)* · `backdrop.rs` | The glass shader and the live capture |
| | `theme.rs` · `caratteri.rs` *(fonts)* · `icone.rs` · `iconapp.rs` · `loghi.rs` *(logos)* | Sizes, colours, fonts, icons and logos |
| **Panel** | `casa.rs` *(home)* · `voci.rs` *(items)* | Home page and what the pill shows |
| | `notifications.rs` · `pile.rs` *(stacks)* · `avvisi.rs` | Notifications, grouping and clicks |
| | `media.rs` · `vlc.rs` · `parole.rs` *(words)* | Media and lyrics |
| | `audio.rs` · `brightness.rs` · `notturna.rs` *(night)* | Volume, brightness (monitor or laptop screen), night light |
| | `appunti.rs` *(clipboard)* · `ripiano.rs` *(shelf)* | Clipboard history and file shelf |
| | `testo.rs` *(text)* · `timer.rs` | Screen text and timers |
| **System** | `eventi.rs` *(events)* | Live alerts and downloads |
| | `processi.rs` · `gioco.rs` *(game)* · `batteria.rs` | Programs, game recap, battery |
| | `schermi.rs` *(screens)* · `finestre.rs` *(windows)* | Monitor choice and jumping to apps |
| | `scorciatoia.rs` *(shortcut)* · `tray.rs` | Global hotkeys and tray icon |
| | `finestra.rs` *(window)* · `lingua.rs` *(language)* | Settings window and translations |
| | `aggiorna.rs` *(update)* · `luogo.rs` *(place)* | Updates and weather city |
| | `pacchetto.rs` *(package)* | Data folder and the Microsoft Store version |
| **Extras** | `banco.rs` *(bench)* | Off-screen renderer behind the demo videos |

Tests live next to the code, plus [`tests/agenti.rs`](tests/agenti.rs), which runs the executable through each shell an agent might use.

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

<a id="credits"></a>

## 🙏 Credits

Island is built on other people's work:

- [Inter](https://github.com/rsms/inter) by Rasmus Andersson, the typeface (SIL OFL 1.1).
- [Phosphor Icons](https://github.com/phosphor-icons/homepage), the icons (MIT).
- [Lobe Icons](https://github.com/lobehub/lobe-icons), the agents' logos (MIT). Names and logos belong to their owners, who have nothing to do with this project.
- [Open-Meteo](https://open-meteo.com), the weather data ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), with city names from [GeoNames](https://www.geonames.org). The notch rounds the numbers and draws its own icons.
- [LRCLIB](https://lrclib.net), the lyrics.
- [Inigo Quilez](https://iquilezles.org/articles/smin/index.htm), for the smooth minimum that makes the glass melt together, and Jorge Jimenez, for the noise that keeps its gradients clean.
- The authors of the Rust libraries inside the program. Every licence is in [Librerie-LICENZA.txt](risorse/Librerie-LICENZA.txt).

[Boring Notch](https://github.com/TheBoredTeam/boring.notch) for Mac and [Dynamic Island for Windows](https://github.com/Fuwni/dynamic-island-windows) were good places to look for ideas. So were [Bencho](https://bencho.dev) by Lorenzo Cabra, [NumberFlow](https://number-flow.barvian.me) by Maxwell Barvian, [affectUI](https://affectui.com) and [transitions.dev](https://transitions.dev) by Jakub Antalik. No code comes from any of them.

The same credits are in the app, under *Settings → About → Credits and licenses*, and in the `Licenses` folder of the download.

## 📄 License

[MIT](LICENSE) for the app's own code. What's listed above keeps its own licence. Issues and pull requests in English are [welcome](https://github.com/snowjug/Island/issues).

<img src="docs/assets/divider.svg" alt="" width="100%">

<div align="center">

<img src="docs/icon.png" alt="Island icon" width="72">

**See who needs you. Answer. Get back to work.**

<sub>Island · MIT · Originally Awesome </sub>

<br>

<a href="#readme-top">⬆&nbsp;Back to top</a>

</div>
