# kvmshare

One keyboard and mouse for a Windows PC and a Mac. Move the mouse off the edge of
one screen and it appears on the other computer — typing follows the mouse.

- One small program (~1 MB), the same on both computers. No installer service, no account.
- Everything sent over the network is encrypted with your shared password.
- Ctrl and Cmd are swapped automatically, so **Ctrl+C on the PC = Cmd+C on the Mac**.

**Host** = the computer whose keyboard and mouse you use.
**Guest** = the other computer.

## 1. Get the program

Download from the Releases page (or build it, see below):

- Windows: `kvmshare-windows-x64.zip`
- Mac (Apple Silicon and Intel): `kvmshare-macos-universal.zip`

## 2. Windows

1. Unzip and double-click `kvmshare.exe`.
   - SmartScreen says "Windows protected your PC" → **More info → Run anyway** (the app is not code-signed).
   - If it is the host, Windows Firewall asks for access → allow **Private networks**.
2. Answer the 3 questions (host or guest, screen side / host address, password).
   They are saved, so next time a double-click is enough.

## 3. Mac

1. Unzip, open Terminal and run: `bash ~/Downloads/kvmshare-macos/install-mac.sh`
2. **System Settings → Privacy & Security**:
   - **Accessibility**: turn on **Terminal** (needed on host and guest).
   - **Input Monitoring**: turn on **Terminal** (needed only if the Mac is the host).
3. Quit Terminal fully (Cmd+Q), open it again, run `kvmshare` and answer the questions.

## 4. Use it

Start the host first; it prints its address (e.g. `192.168.1.20`). Start the guest and give it that
address. The guest reconnects by itself if the host restarts.

Move the mouse past the edge you chose (right or left) → you control the guest.
Move back the other way → you are home again.

**Emergency key:** if anything gets stuck, press **Scroll Lock** on the host keyboard
(F14 on an Apple keyboard). Control returns to the host immediately. Losing the
network also returns control to the host within 10 seconds.

## Command line

```
kvmshare                  start with saved settings (first run asks questions)
kvmshare setup            change saved settings
kvmshare host  --side right --port 24800 --password "long secret"
kvmshare guest --host 192.168.1.20 --port 24800 --password "long secret"
         guest options: --speed 1.5   (pointer speed on the guest)
                        --swap / --no-swap   (force Ctrl<->Cmd swap on or off)
```

Settings live in `~/.kvmshare.json` (Windows: `C:\Users\<you>\.kvmshare.json`).
The password is stored there in plain text — use one you don't use anywhere else.

## Start automatically

- Windows: press Win+R, type `shell:startup`, and put a shortcut to `kvmshare.exe` there.
- Mac: auto-start is not included yet; keep a Terminal window running `kvmshare`.

## Things to know

- Both computers must be on the same network and run the same kvmshare version.
- TCP port 24800 must be allowed into the host.
- Multiple monitors work; the switching edge is the far right (or far left) of all monitors together.
- A Windows guest cannot type into programs running "as administrator" unless kvmshare
  is also started as administrator (Windows security rule).
- Ctrl+Alt+Del cannot be sent (Windows reserves it).
- Clipboard sharing is not included.

## Build it yourself

Install Rust (https://rustup.rs), then in this folder: `cargo build --release`.
The program is `target/release/kvmshare(.exe)`. Build on each OS for that OS.
Pushing a tag like `v0.1.0` to GitHub builds both downloads automatically
(`.github/workflows/build.yml`).

## How it works (short)

The host captures input with a low-level hook (Windows) or event tap (macOS). When the
cursor reaches the chosen edge, it parks the cursor, blocks local input and sends the
events (encrypted, ChaCha20-Poly1305, key derived from the password) over TCP. The guest
replays them with `SendInput` (Windows) or `CGEvent` (macOS) and tells the host when the
cursor leaves its opposite edge.
