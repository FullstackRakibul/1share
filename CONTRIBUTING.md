# Contributing to 1share

Thanks for helping. 1share is maintained by one person, so small, clear contributions get
reviewed fastest.

By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to help

- **Report bugs.** Use the [bug report form](https://github.com/FullstackRakibul/1share/issues/new/choose).
  Say which computer was the host and which was the guest, and attach the log from the
  app's **Log** section.
- **Test on your OS mix.** Every pair of systems behaves a little differently (Windows ↔ macOS,
  macOS ↔ Linux, X11 vs Wayland guests, different keyboard layouts). Reports of what works are
  useful too.
- **Improve the docs.** The [README](README.md) and the website (`docs/index.html`) are the
  only manual.
- **Write code.** For anything bigger than a small fix, open an issue first so we can agree
  on the approach before you spend time on it.

**Security problems:** never open a public issue. Follow [SECURITY.md](SECURITY.md) instead.

## Build from source

Install Rust from <https://rustup.rs>, then:

```
cargo build --release
```

The program is `target/release/1share` (`1share.exe` on Windows). Build on each OS for that
OS. `cargo build --release --no-default-features` builds the command-line-only version,
without the window and tray.

### Windows

Either toolchain works:

- **MSVC** (the rustup default): install Visual Studio or the Build Tools with the
  "Desktop development with C++" workload.
- **GNU** (`stable-x86_64-pc-windows-gnu`, no Visual Studio): install [MSYS2](https://www.msys2.org)
  and its UCRT64 toolchain, which provides `dlltool`, `as` and `windres`:

  ```
  pacman -S mingw-w64-ucrt-x86_64-toolchain
  ```

  Then add `C:\msys64\ucrt64\bin` to the **end** of `PATH` before building:

  ```
  # PowerShell
  $env:PATH += ";C:\msys64\ucrt64\bin"
  # Git Bash
  export PATH="$PATH:/c/msys64/ucrt64/bin"
  ```

The exe gets its icon only if `assets/icon.ico` exists (CI renders it from `assets/icon.svg`;
see the README for the local command). Without it the build still works.

### macOS

Install the Xcode Command Line Tools:

```
xcode-select --install
```

### Linux

Install the development packages (Debian / Ubuntu names, the same ones CI uses):

```
sudo apt install libgtk-3-dev libayatana-appindicator3-dev libxdo-dev libx11-dev \
  libxcb1-dev libudev-dev libxtst-dev libxi-dev libdbus-1-dev pkg-config
```

## Before you open a pull request

Run these and make sure they pass:

```
cargo fmt
cargo clippy -- -D warnings
cargo test
```

Then:

- **One topic per pull request.** Small and focused is easier to review than one large
  change that does several things.
- **Describe how you tested.** Name the systems and which one was the **host** and which
  the **guest** (for example "Windows 11 host, macOS 15 guest, Wi-Fi").
- **Update the docs** (README and/or `docs/index.html`) if you change what the user sees or
  does.
- **Wire-protocol changes:** if you change anything sent between computers (message types,
  their fields or encoding, the handshake), bump `PROTOCOL_VERSION` in `src/proto.rs` and say
  so in the pull request. Older and newer versions refuse each other, so this needs a note in
  the release.

## Licensing

1share is licensed under the [GNU General Public License, version 3 or later](LICENSE).
Contributions are accepted under the same license (inbound = outbound): by opening a pull
request you agree that your contribution is licensed under GPL-3.0-or-later. Only submit code
you wrote yourself or that is compatible with that license.
