# Roster: Roblox account manager

Play on several Roblox accounts at the same time, each in its own window.

Roster is a small Windows app written in Rust. It keeps every account signed in separately, so your main and your alts can all be open at once.

![Roster with two accounts signed in](docs/roster.png)

## Install

1. Download `RosterSetup.exe` from the [latest release](https://github.com/aktscripts/roster/releases/latest).
2. Run it. It installs for your Windows user only and does not need an administrator.

You need Windows 10 or 11, 64-bit. The installer is not signed, so Windows may say it does not recognise the app. Choose "More info", then "Run anyway".

Roster checks for a new version when it opens and every 12 hours. When there is one, an Update button appears at the top. Nothing is installed until you press it. You can also check in Settings, or by right-clicking the Roster icon next to the clock. Updating keeps your accounts signed in.

## What it does

- Runs one Roblox window per account, all at the same time
- Switches accounts without signing out
- Joins as soon as you paste a link to a game, a private server or an invite, including invites from RoPro, RoGold and similar tools
- Launches several accounts together, into the same server if you want
- Joins the game another of your accounts is in
- Joins a player by username when their settings allow it, and keeps the last ones you joined one click away
- Shows who is playing what, and stops a game with one click
- Mutes any account, or every game in the background
- Tells you when an account is disconnected or its game closes, with a Rejoin button
- Keeps play history, pinned servers and notes for each account

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl + K | Find an account |
| Alt + 1 to 9 | Switch to that account |
| Esc | Close a dialog |

## Your sign-in

You sign in on roblox.com, inside a Microsoft Edge WebView2 window. Each account has its own browser profile. Roster does not read, store or send your password or cookies.

Everything is saved in `%LOCALAPPDATA%\Roster` on your PC. Roster contacts Roblox, for the website you sign in to and for public game names and pictures, and GitHub, to check for updates. If you paste an invite from another site, such as RoPro, Roster opens that page once to find the server.

## How it runs more than one Roblox

Roblox allows one window by checking for two named Windows objects. Roster holds those names before Roblox starts, so each new window opens normally. It does not modify, inject into or read the memory of the Roblox client.

Open Roster before Roblox. If Roblox is already open, Roster asks to close it when you start a game.

Follow the rules of Roblox and of the games you play. Some games do not allow alts.

## Build it

You need Windows 10 or 11, [Rust](https://rustup.rs) and the Visual Studio C++ build tools with a Windows SDK.

```
cargo build --release
```

The app is `target\release\roster.exe`.

To make the installer too, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run `ISCC.exe installer\roster.iss`. If you publish your own copy, change `repository` in `Cargo.toml` so updates come from your project.

If linking fails with `cannot open file 'msvcrt.lib'`, Rust found an incomplete Visual Studio install. Run the command from the "x64 Native Tools Command Prompt" of a complete one.

## Release a new version

1. Raise `version` in `Cargo.toml`, for example from `1.0.0` to `1.0.1`.
2. Push to `main`.

GitHub tests and builds the app, makes the installer and publishes the release. Everyone who has Roster is then offered the update. A push that does not change the version is only tested.

## Licence

[MIT](LICENSE)

## Credits

- Interface made with [Slint](https://slint.dev), used under its royalty-free licence
- Icons from [Lucide](https://lucide.dev), see `ui/icons/LICENSE.txt`

Roster is not made by, linked to or approved by Roblox Corporation.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)
