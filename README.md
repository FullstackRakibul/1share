# 1share

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/FullstackRakibul/1share)](https://github.com/FullstackRakibul/1share/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/FullstackRakibul/1share/build.yml?label=build)](https://github.com/FullstackRakibul/1share/actions/workflows/build.yml)

**One keyboard and mouse for all your computers: Windows, macOS and Linux.**

[![Watch the 47-second intro](docs/media/1share-intro-poster.jpg)](https://fullstackrakibul.github.io/1share/#watch)

[▶ Watch the 47-second intro](https://fullstackrakibul.github.io/1share/#watch)

**Website:** https://fullstackrakibul.github.io/1share/

Move the mouse off the edge of one screen and it appears on the next computer, and your
typing follows the mouse. 1share connects the computers over your local network, so
there are no cables, no KVM switch and no account.

- A small app with a tray (menu bar) icon. Settings fit in one window.
- The computers find each other on the network: no IP addresses to type.
- Copy on one computer, paste on the other: text and pictures.
- Everything sent over the network is encrypted with your shared password.
- Ctrl and Cmd are swapped automatically between PC and Mac, so **Ctrl+C on the PC = Cmd+C on the Mac**.
- **Remote (preview):** help someone on the office network by sending a link: they run the
  1share it downloads (nothing is installed), click Allow, and you see and control their screen in a 1share window.

**Host** = the computer whose keyboard and mouse you use.
**Guest** = a computer you control from the host.

1share was formerly kvmshare: your saved settings are picked up automatically.

## Supported systems

| System | Host | Guest |
|--------|:----:|:-----:|
| Windows 10 / 11 (x64) | ✅ | ✅ |
| macOS 11 or newer (Apple Silicon and Intel) | ✅ | ✅ |
| Linux (x86_64), X11 session | ✅ | ✅ |
| Linux (x86_64), Wayland session | ❌ ([why](#linux-on-wayland)) | ✅ |

All computers must run 1share 0.2 or newer. An older version is refused with
"the other computer runs an older 1share, update both".

## Install

Download the file for your system from the **Releases** page.

### Windows: `1share-VERSION-windows-x64-setup.exe`

1. Run the setup. It isn't code-signed, so SmartScreen may say "Windows protected your PC":
   click **More info → Run anyway**.
2. Choose **Install for all users** (Program Files, needs admin) or **for me only**
   (no admin needed).
3. Tick **Start 1share with Windows** if you want it to start at login. You can change
   this later in the app.

The all-users install adds a Windows Firewall rule so other computers on a **private**
network can reach 1share. With a per-user install, Windows asks the first time 1share
is a host: allow **Private networks**.

### macOS: `1share-VERSION-macos-universal.dmg`

1. Open the DMG and drag **1share** to **Applications**.
2. The app isn't notarized by Apple. The first time, **right-click 1share → Open → Open**.
   On macOS 15 or newer, if there is no Open button: try to open it once, then go to
   **System Settings → Privacy & Security** and click **Open Anyway**.
3. 1share lives in the menu bar (no Dock icon). On first start it opens the settings
   for the permissions below.

**Permissions** (System Settings → Privacy & Security):

- **Accessibility**: turn on **1share** (host and guest).
- **Input Monitoring**: turn on **1share** (only if this Mac is the host).

Quit 1share from its menu bar icon and open it again after changing them.

**After every update**, macOS keeps the old permission but it no longer matches the new
app (the app is signed ad hoc, and the permission is tied to the signature). In both lists
select 1share, remove it with **−**, then add `/Applications/1share.app` again with **+**.

### Linux: `.deb`, `.rpm` or `.AppImage`

- Debian / Ubuntu: `sudo apt install ./1share_VERSION_amd64.deb`
- Fedora / openSUSE: `sudo dnf install ./1share-VERSION.x86_64.rpm`
- Anything else: `chmod +x 1share-VERSION-x86_64.AppImage`, then run it.

**Permissions:** 1share reads the keyboard and mouse from `/dev/input` (host) and creates a
virtual keyboard and mouse through `/dev/uinput` (guest). Both need your user in the
`input` group, once:

```
sudo usermod -aG input $USER
```

Then log out and log in again.

The .deb and .rpm also install a udev rule (`/lib/udev/rules.d/70-1share.rules`) that gives
the `input` group access to `/dev/uinput`. An AppImage can't install it; if the guest
can't create its virtual devices, 1share shows the one command that adds the rule.

**Tray icon:** it needs AppIndicator support. Ubuntu has it. On stock GNOME (Fedora,
Debian) install the "AppIndicator and KStatusNotifierItem Support" extension, or the
window is your only way to control 1share (closing it minimizes it).

#### Linux on Wayland

- **Guest: works.** Input goes through uinput, which works under Wayland. 1share reads the
  screen size from XWayland. Without XWayland, set it yourself:
  `1share guest --screen 2560x1440` (or `"screen": "2560x1440"` in the settings file).
- **Host: not possible.** On Wayland, apps can't read or move the mouse pointer, and
  1share needs both to know when the pointer reaches the edge of the screen. Log in with
  an X11 (Xorg) session to use a Linux computer as the host ("Ubuntu on Xorg" on the login
  screen), or make that computer the guest.

## Use it

1. Open 1share on both computers.
2. On the computer with the keyboard and mouse, choose **Host**. Click the screen on the
   side where the guest stands (left or right of this computer).
3. On the other computer, choose **Guest**. The host appears in the list after a moment;
   pick it, or type its address if it doesn't appear.
4. Type the **same password** on both (at least 8 characters) and press **Start**.

Move the mouse past the edge you chose to control the guest. Move it back the other way
to return. The tray icon turns green while you are controlling the other computer.

1share remembers everything. With **Start at login** on, it starts hidden in the tray and
reconnects by itself. Closing the window keeps it running in the tray; use **Quit** from
the tray menu to stop it.

**Tray menu:** status, **Pause sharing** (stay on this computer until you untick it),
**Share clipboard**, the number of Remote sessions, **Create remote link** (copies a new
link, see [Remote](#remote-preview)), **Open 1share…**, **Quit**.

**Emergency key:** if anything gets stuck, press **Scroll Lock** or **Pause** on the host
keyboard (F14 or F15 on an Apple keyboard). Control returns to the host at once. If the
network drops, control also returns to the host within 10 seconds.

**Clipboard:** when the mouse crosses to the other computer, whatever you copied goes with
it: text up to 2 MB and pictures up to about 32 MB (for example a 4K screenshot). Choose
*off*, *text* or *text + images* in the app (`--clipboard off|text|text+images` on the
command line).

## Remote (preview)

See and control another computer's screen: for helping a colleague, or reaching your own
computer in the next room. The person being helped installs nothing.

> **Preview: the connection is not encrypted yet.** Pictures and keystrokes cross the
> network readable. Use Remote only between your own computers or on a test network until
> encryption arrives.

1. Open the **Remote** tab and click **Create link** (or **Create remote link** in the tray,
   which also copies it). The link looks like `http://192.168.1.20:24810/j/K7Q2-9PXM`.
2. Send it (chat, email). It works for one computer, for 10 minutes; the countdown shows
   under the link.
3. The other person opens it and clicks **Download 1share** (a few MB; nothing is
   installed). What they get is 1share itself, named like
   `1share_192.168.1.20-24810_K7Q2-9PXM.exe` (no `.exe` on a Mac or Linux): the name carries
   your address and the one-time code, so they type nothing. A browser's " (1)" is fine.
4. Started under that name, 1share skips the normal app and only asks **Allow control**,
   **View only** or **Deny**. Their computer then appears under **Sessions** with its name,
   network address, mode and time. On their screen a small always-on-top window says
   **Your screen is shared** with a **Stop** button.
5. **Open** shows their screen in a 1share window, scaled to fit. With control allowed, your
   mouse and keyboard work there (Ctrl and Cmd swap between PC and Mac). **End** stops the
   session and closes 1share on their computer; so do **Stop** and closing the small window
   there.

On their computer this copy of 1share shows no tray icon and no tabs, reads and writes no
settings, and leaves nothing behind; it exits when the session ends. Run again later, its
link is used up, so it asks for a new one: create another link and they paste it into the
box. `1share assist` (optionally followed by a link) starts the same mode by hand.

Before 1share connects from their side, the link page and download can be opened again;
the first connection uses the link up. Five wrong or expired links from one address block
that address for a minute (computers behind the same router share one address).

Every session is written to `~/.1share-sessions.log` (`C:\Users\<you>\.1share-sessions.log`):
who, from which address, view or control, when, how long, and who ended it. It also shows
in the Log on the Settings tab.

**Address in links:** the computer's main network address. For Tailscale or a second
network card, start the app with `1share --address 100.64.0.7` (an IPv4 address or a host
name).

**What gets downloaded:** someone on the same OS as you gets your own 1share program. For
the other systems, put their 1share builds in a folder called `builds` next to your app
(next to `1share.exe` on Windows, next to `1share.app` on a Mac, next to the AppImage or
`1share` on Linux):

```
1share(.exe)
builds/
  1share-windows.exe   <- 1share built for Windows
  1share-macos         <- 1share built for macOS (the program, not the .app)
  1share-linux         <- 1share built for Linux
```

Only the ones you need (most offices: none, if everyone uses the same OS as you). If a
build is missing, the link page says which file to put where instead of offering a
download. Mac and Linux users get the exact Terminal commands on the link page, because a
downloaded program can't be started by double-clicking there.

**On the computer being helped:**

- Windows: nothing to set up. Unsigned builds trigger a SmartScreen warning (More info → Run
  anyway). 1share can't click into windows that run as administrator unless it runs as
  administrator too.
- macOS: the first time, allow **Screen Recording** and **Accessibility** for it in
  System Settings.
- Linux: works on X11. On Wayland the desktop asks to approve screen sharing.

**What was tested.** Windows 11, one PC, View only, with the real program: link → link
page → download (served as `1share_<ip>-<port>_<TOKEN>.exe`, byte for byte the helper's own
1share) → the copy starts in Assist mode, checks its link and streams the real screen
(1920×1080, sent as 1600×900) → End closes it → `sessions.log`; then the same copy run again
asks for a new link (`cargo build && cargo test live_session -- --ignored`; the Allow step
is skipped there by a debug-only switch). Automated tests cover tokens, expiry, single use,
the per-address limit, the link check, the link page, which file is served for which OS and
the missing-build page, file-name detection (" (1)", renamed copies, plain `1share.exe`,
broken names), pasted links, the input messages and ending a session. Earlier rounds of the
prototype also tested, on Linux with a virtual screen, clicks landing within 1 px and typing
with capitals. **Not tested yet:** clicking through the Allow window and the sharing bar by
hand, control between two real computers (including clicks at 125 % and 150 % display
scaling), the in-app viewer by hand, macOS and Linux.

**Not in the preview yet:** encryption, a stop key, smoother video (H.264) and choosing a
monitor.

## Network and firewall

- All computers must be on the same local network.
- The host listens on **port 24800, TCP and UDP**. Pointer movement goes over UDP when it
  can, and falls back to TCP after 2 seconds if UDP is blocked.
- Finding the host uses mDNS (Bonjour) on **UDP port 5353**. If it is blocked, type the
  host's address on the guest; everything else still works.
- Windows: the installer's rule covers all of this on private networks. If your network is
  marked **Public**, change it to Private (Settings → Network → your network) or allow 1share
  for public networks in Windows Defender Firewall.
- macOS: if the firewall is on, allow incoming connections for 1share when asked.
- Linux with ufw: `sudo ufw allow 24800 && sudo ufw allow 5353/udp`.
- Remote: the helper's 1share listens on **TCP port 24810** once a link is created (the
  computer being helped only connects out). Windows' installer rule covers it; with ufw,
  `sudo ufw allow 24810/tcp` on the helper's computer.

## Security

The connection uses the Noise protocol (`Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s`) with a key
derived from the password by Argon2id: someone without the password can neither read nor
send input. A wrong password is reported as "the password is different on the two
computers".

The password is kept in the system keychain (Windows Credential Manager, macOS Keychain,
or the Secret Service / GNOME Keyring on Linux). The other settings are in `~/.1share.json`
(`C:\Users\<you>\.1share.json` on Windows). If no keychain is available, the password is
stored in that file in plain text, so pick one you don't use anywhere else.

## Troubleshooting

- **The guest doesn't find the host.** Both must be on the same network (not a guest Wi-Fi
  that isolates devices), and UDP 5353 must not be blocked. Type the host's address
  instead: the host window shows it ("This computer's address").
- **"the password is different on the two computers"**: type it again on both; it is
  case-sensitive.
- **"the other computer runs an older 1share, update both"**: install the same version on
  both computers.
- **Connected, but the mouse doesn't cross.** Check the side: on the host, click the screen
  where the guest really stands. With several monitors, the edge is the far left or far
  right of all of them together.
- **macOS: nothing happens / keys don't arrive.** Redo the Accessibility and Input
  Monitoring steps above (remove and add again after an update), then quit and reopen 1share.
- **Linux: "can't read the keyboard and mouse" or "can't create its virtual keyboard and
  mouse"**: run `sudo usermod -aG input $USER`, log out and in. For an AppImage, also add the
  udev rule 1share shows.
- **Linux host on Wayland:** not supported, see [above](#linux-on-wayland).
- **A Windows guest can't type into a program running as administrator**: Windows blocks
  that unless 1share also runs as administrator.
- **Ctrl+Alt+Del** can't be sent to a Windows guest: Windows reserves it.
- **Touchpads:** a touchpad on a Linux host moves the pointer with one finger, without the
  desktop's acceleration, and two-finger scrolling isn't passed on (a mouse wheel is).
  Scrolling on Windows and macOS hosts, touchpad included, is smooth on every guest.
- **Something is stuck.** Press Scroll Lock (F14 on a Mac keyboard) on the host. The app's
  **Log** section (at the bottom of the window) shows what happened.

## Command line

The app is the normal way to use 1share, but everything also works without a window:

```
1share                  open the app (window and tray icon)
1share --tray           open the app hidden in the tray
1share --address A      with either of those: Remote links use address A
1share setup            answer the setup questions in the terminal, then run
1share host  [--side right|left] [--port 24800] [--password P] [--clipboard MODE]
1share guest [--host ADDRESS|auto] [--port 24800] [--password P] [--speed 1.0]
             [--swap|--no-swap] [--clipboard MODE] [--screen WIDTHxHEIGHT]
```

Without `--host`, the guest finds the host by itself and, if there are several, asks which
one. `--speed` scales the pointer speed on the guest; `--swap` / `--no-swap` forces the
Ctrl↔Cmd swap on or off.

## Build it yourself

Install Rust (https://rustup.rs), then run `cargo build --release` in this folder. You get
`target/release/1share` (`1share.exe` on Windows), the only program: the copy that Remote
links hand out is the same file. Build on each OS for that OS. `cargo build --release --no-default-features --features share` builds
the command-line-only version, without the window, tray and Remote.

Cargo features: `gui` (window and tray), `share` (keyboard and mouse sharing), `remote`
(Remote, both sides; needs `gui`), all on by default.

**Windows without Visual Studio** (the `stable-x86_64-pc-windows-gnu` toolchain): install
[MSYS2](https://www.msys2.org) and its UCRT64 toolchain (`pacman -S mingw-w64-ucrt-x86_64-toolchain`),
then add its `bin` folder to the end of `PATH` before building. Some dependencies need its
`dlltool` and `as`, and its `windres` embeds the icon, version info and manifest (the build
script copes with Git Bash's own MinGW folder coming first in `PATH`):

```
# Git Bash
export PATH="$PATH:/c/msys64/ucrt64/bin"
# PowerShell
$env:PATH += ";C:\msys64\ucrt64\bin"
```

The exe gets its icon only if `assets/icon.ico` exists. CI renders it from `assets/icon.svg`;
locally, render it yourself (for example with ImageMagick:
`magick -background none assets/icon.svg -define icon:auto-resize=256,64,48,32,16 assets/icon.ico`).

On Linux, install the development packages first (Debian / Ubuntu names):

```
sudo apt install libgtk-3-dev libayatana-appindicator3-dev libxdo-dev libx11-dev \
  libxcb1-dev libudev-dev libxtst-dev libxi-dev libdbus-1-dev pkg-config \
  libclang-dev libxrandr-dev libpipewire-0.3-dev libwayland-dev libegl-dev
```

(The last line is Remote's screen capture.)

Pushing a tag like `v0.2.0` to GitHub builds every installer and attaches them to the
release (see `.github/workflows/build.yml`). The version comes from `Cargo.toml`.

The Cargo package is named `oneshare`, because Cargo package names can't start with a
digit. The program it builds is still called `1share`.

## How it works (in short)

The host captures input with low-level hooks (Windows), an event tap (macOS) or evdev
(Linux). When the cursor reaches the chosen edge, the host parks the cursor, stops local
input and sends the events to the guest, which replays them with `SendInput` (Windows),
`CGEvent` (macOS) or a uinput virtual device (Linux). The guest tells the host when the
cursor leaves through its opposite edge. Hosts announce themselves with mDNS
(`_1share._tcp`). Scrolling travels in 1/120-notch units, so touchpads and high-resolution
wheels stay smooth.

## License

Copyright (C) 2026 Rakibul Hasan.

1share is free software: you can use, study, share and change it under the terms of the
GNU General Public License, version 3 or (at your option) any later version. See
[LICENSE](LICENSE).

If you distribute 1share or a modified version of it, you must release the complete source
code of what you distribute under the same license. 1share comes with no warranty.
