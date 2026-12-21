# 1share

**One keyboard and mouse for all your computers: Windows, macOS and Linux.**

Move the mouse off the edge of one screen and it appears on the next computer, and your
typing follows the mouse. 1share connects the computers over your local network, so
there are no cables, no KVM switch and no account.

- One small program (~1 MB), the same on every computer. No installer service, no sign-up.
- Everything sent over the network is encrypted with your shared password.
- Ctrl and Cmd are swapped automatically between PC and Mac, so **Ctrl+C on the PC = Cmd+C on the Mac**.

**Host** = the computer whose keyboard and mouse you use.
**Guest** = a computer you control from the host.

## Supported systems

| System  | Host | Guest | Status |
|---------|:----:|:-----:|--------|
| Windows 10 / 11 (x64) | ✅ | ✅ | Supported |
| macOS (Apple Silicon and Intel) | ✅ | ✅ | Supported |
| Linux | — | — | **Planned, not available yet.** The program builds on Linux, but it can't capture or send input there yet. |

## 1. Get the program

Download it from the Releases page, or build it yourself (see below):

- Windows: `1share-windows-x64.zip`
- Mac (Apple Silicon and Intel): `1share-macos-universal.zip`

## 2. Windows

1. Unzip and double-click `1share.exe`.
   - If SmartScreen says "Windows protected your PC", click **More info → Run anyway** (the app is not code-signed).
   - If this PC is the host, Windows Firewall asks for access. Allow **Private networks**.
2. Answer the 3 questions: host or guest, screen side or host address, and password.
   1share saves your answers, so next time a double-click is enough.

## 3. Mac

1. Unzip, open Terminal and run: `bash ~/Downloads/1share-macos/install-mac.sh`
2. Open **System Settings → Privacy & Security**:
   - **Accessibility**: turn on **Terminal** (needed on host and guest).
   - **Input Monitoring**: turn on **Terminal** (needed only if the Mac is the host).
3. Quit Terminal completely (Cmd+Q), open it again, run `1share` and answer the questions.

## 4. Use it

Start the host first. It prints its address (for example `192.168.1.20`). Then start the
guest and give it that address. If the host restarts, the guest reconnects by itself.

Move the mouse past the edge you chose (right or left) to control the guest.
Move it back the other way to return to the host.

**Emergency key:** if anything gets stuck, press **Scroll Lock** on the host keyboard
(F14 on an Apple keyboard). Control returns to the host at once. If the network drops,
control also returns to the host within 10 seconds.

## Command line

```
1share                  start with saved settings (first run asks questions)
1share setup            change saved settings
1share host  --side right --port 24800 --password "long secret"
1share guest --host 192.168.1.20 --port 24800 --password "long secret"
       guest options: --speed 1.5   (pointer speed on the guest)
                      --swap / --no-swap   (force Ctrl<->Cmd swap on or off)
```

Settings are saved in `~/.1share.json` (on Windows, `C:\Users\<you>\.1share.json`).
The password is stored there in plain text, so pick one you don't use anywhere else.

## Start automatically

- Windows: press Win+R, type `shell:startup`, and put a shortcut to `1share.exe` there.
- Mac: auto-start isn't included yet. Keep a Terminal window open running `1share`.

## Things to know

- All computers must be on the same network and run the same 1share version.
- The host must accept incoming connections on TCP port 24800.
- Multiple monitors work. The switching edge is the far right (or far left) of all monitors together.
- A Windows guest can't type into programs running "as administrator" unless 1share
  is also started as administrator (a Windows security rule).
- Ctrl+Alt+Del can't be sent, because Windows reserves it.
- Clipboard sharing isn't included.

## Build it yourself

Install Rust (https://rustup.rs), then run `cargo build --release` in this folder.
The program is `target/release/1share` (`1share.exe` on Windows). Build on each OS for that OS.
Pushing a tag like `v0.1.0` to GitHub builds both downloads automatically
(see `.github/workflows/build.yml`).

The Cargo package is named `oneshare`, because Cargo package names can't start with a
digit. The program it builds is still called `1share`.

## How it works (in short)

The host captures input with a low-level hook (Windows) or an event tap (macOS). When the
cursor reaches the chosen edge, the host parks the cursor, blocks local input and sends the
events over TCP. The events are encrypted with ChaCha20-Poly1305, using a key derived from
the password. The guest replays them with `SendInput` (Windows) or `CGEvent` (macOS), and
tells the host when the cursor leaves through its opposite edge.
