# 1share Remote prototype: link mode

Help someone on the office network by sending them a link. They open it, run the
small **1share Assist** file (nothing is installed), click **Allow**, and you see and
control their screen in your browser.

> **Prototype.** The connection is **not encrypted** yet. Use it only between your own
> computers or on a test network. v1 adds encryption (see the plan doc).

## Build (on each OS you need Assist for)

```
cargo build --release
```

You get two programs in `target/release/`:

| Program | Runs on | What it does |
| --- | --- | --- |
| `1share-remote` | your computer (the helper) | makes links, serves the link page and the Assist download, shows the remote screen |
| `1share-assist` | the employee's computer | asks Allow / View only / Deny, sends the screen, plays your mouse and keyboard |

Linux build needs: `sudo apt install libxcb1-dev libxrandr-dev libdbus-1-dev libgtk-3-dev libxdo-dev pkg-config`.
Windows with the GNU toolchain needs MSYS2 binutils on PATH (same as 1share). Build from
PowerShell, or put MSYS2 first: in Git Bash, Git's own `link` command hides the MSVC linker.

```
export PATH="$PATH:/c/msys64/ucrt64/bin"
cargo +stable-x86_64-pc-windows-gnu build --release
```

## Set up the helper computer

Put the Assist builds in a folder called `assist` **next to** `1share-remote`:

```
1share-remote(.exe)
assist/
  1share-assist.exe        <- Windows build of 1share-assist
  1share-assist-macos      <- macOS build
  1share-assist-linux      <- Linux build
```

Only the ones you have are needed (most offices: just the Windows one).

## Use it

1. Run `1share-remote`. Allow it through the firewall on **private networks** (port 24810).
   Links use this computer's main network address. To use another one (Tailscale, a
   second network card), start it with `1share-remote --address 100.64.0.7`.
2. Open **http://localhost:24810** on the same computer and click **Create link**.
3. Send the link to the employee (chat, email). It works once, for 10 minutes.
4. They open it, download the file, run it, and click **Allow control** or **View only**.
5. Their computer appears under **Sessions**. Click **Open screen**.
6. Click the screen to type on it. To stop, click **End session** in the viewer (Assist closes
   on the employee's computer), or the employee closes the Assist window.

Every session is written to `sessions.log` next to `1share-remote`: who, from which address,
view or control, when it started and how long it lasted, and who ended it.

Five wrong or expired links from one address block that address for a minute.

The downloaded file is named like `1share-assist_192.168.1.20-24810_K7Q2-9PXM.exe`.
The name carries your address and the one-time code, so the employee types nothing.
Don't rename it. (Browsers adding " (1)" for repeat downloads is fine.)

## What was tested

Linux, virtual screen:

- Link creation, link page, download with the address in the file name.
- Assist reads its own file name and connects; a used link is refused (410).
- The dashboard and viewer refuse other computers (403); only localhost can open them.
- Live screen in the viewer; clicks land within 1 px; typing including capitals.
- Stopping Assist ends the session and removes it from the dashboard.

Windows 11, both programs on one computer, Assist in View only mode:

- Both programs build (Assist didn't compile on Windows before: see below).
- The downloaded Assist reads its own file name, connects, and streams JPEG frames.
- **End session** in the viewer closes Assist; the end is written to `sessions.log`.
- A used link gives 410; after five wrong links the address gets 429 for a minute.
- The dashboard refuses a foreign `Host` header and the API and viewer socket refuse a
  foreign `Origin` (403).

Not yet tested: control between two real Windows computers (including clicks at 125 % and
150 % display scaling), and macOS. On macOS the employee must allow **Screen Recording**
and **Accessibility** for 1share Assist the first time.

## Fixed in this round

- **Assist didn't build on Windows**: the capture thread was handed an xcap `Monitor`, which
  holds an `HMONITOR` and can't move between threads there. The thread now opens the monitor itself.
- **Clicks missed with Windows display scaling**: xcap measures the screen in physical pixels,
  enigo in scaled ones. Assist now declares itself DPI-aware, so both use physical pixels.
- **Typed letters appeared up to 2 s late**: change detection sampled every 97th byte and
  missed small changes. Assist now compares whole frames.
- **Any website could reach the helper pages**: localhost was checked by IP only, so DNS
  rebinding or a cross-site WebSocket from a page in the helper's browser could open the viewer.
  `Host` and `Origin` are now checked as well.
- **End only closed the viewer tab**: the session kept streaming. End now stops it.
- Mouse buttons no longer stick when released outside the viewer; trackpad scrolling no longer races.
- Computer names with spaces, `&` or non-ASCII letters are sent correctly; the dashboard escapes them.
- The link page gives Mac and Linux users the exact Terminal commands to start Assist.

## Limits of the prototype

- Not encrypted (v1: Noise or TLS).
- JPEG frames at up to 10 per second, main screen only (v1: H.264, monitor picker).
- No Scroll Lock panic key yet (phase 1b).
- No always-on-top sharing bar yet: the Assist console window is the indicator.
- Windows: can't control windows that run as administrator unless Assist does too;
  unsigned file → SmartScreen warning.

License: GPL-3.0-or-later. © 2026 Rakibul Hasan.
