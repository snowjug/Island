# Publishing Island on the Microsoft Store

The Store signs the package, so installs show no SmartScreen warning. Individual registration is free.

## Steps

1. Register at [storedeveloper.microsoft.com](https://storedeveloper.microsoft.com) (individual account).
2. In [Partner Center](https://partner.microsoft.com/dashboard), create an app and reserve the name **Island Notch**.
   Plain "Island" is taken: the Store already has "Island for Windows".
3. Open **Product management → Product identity** and copy *Package/Identity/Name*, *Package/Identity/Publisher* and
   *PublisherDisplayName*.
4. On GitHub: **Actions → Store package → Run workflow**, paste those values, and download the `Island-msix` artifact.
5. In the submission, upload the MSIX, then fill in the listing below.

## Listing

| Field | Value |
|---|---|
| Category | Utilities & tools |
| Price | Free |
| Privacy policy URL | `https://github.com/snowjug/Island/blob/main/PRIVACY.md` |
| Support contact | `https://github.com/snowjug/Island/issues` |
| Logo | [`store/listing/logo-300.png`](../store/listing/logo-300.png) |
| Screenshots | [`store/listing/screenshot-1.png`](../store/listing) to `screenshot-5.png` |

**Short description**

> A liquid glass notch for Windows 11 that shows which AI coding agent needs you, lets you answer it, and keeps music,
> system stats, notifications and clipboard one hover away.

**Description**

> Island is a small glass notch at the top of your screen. It stays out of the way until you need it.
>
> • See which AI coding agent is waiting for you (Claude Code, Codex, Gemini CLI, Copilot CLI and more). With T3 Code,
> also see which are working or done.
> • Allow or Deny what Claude Code, Codex or Copilot CLI wants to do, right from the notch, after reading all of it.
> • Music and lyrics, volume and per-app mixer, system stats, notifications, clipboard, timer, and copying text from
> anything on screen.
>
> Free and open source. No account, no telemetry. The AI agent features need those developer tools installed.

**Restricted capability `runFullTrust`** (Partner Center asks why):

> Island is a native Win32 desktop app (Rust, Direct2D). It needs full trust to draw a topmost notch over other
> windows, read Windows notifications, control audio devices and connect to developer tools the user chooses.

**Notes for certification**

> No account or setup is needed. There is no main window: after launch a small pill appears at the top centre of the
> primary screen. Move the pointer to it to open the panel. Right-click the pill or its tray icon for settings. The AI
> agent features need third-party developer tools and can be skipped.

## What differs in the Store version

- Updates come from the Store; the in-app updater is off.
- *Start with Windows* uses the Store's startup task, which you can also manage in Windows Settings.
- The night light button opens Windows' night light page (packaged apps can't change it directly).
- Agents are connected through the `island-notch.exe` alias, which stays the same across updates.

## Checking a build

CI runs `store.ps1`, installs the package with a throwaway certificate and runs [`store/test.ps1`](../store/test.ps1)
on every push: the alias and hook, startup and settings location.
