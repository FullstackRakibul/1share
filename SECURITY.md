# Security policy

1share sends keyboard and mouse input between computers, so a security bug can mean someone
else typing on your computer. Reports are very welcome.

## Supported versions

| Version | Supported |
|---------|:---------:|
| 0.2.x   | ✅ |
| < 0.2   | ❌ |

Security fixes are released for the latest 0.2.x version only.

## How to report

Please report privately. **Do not open a public issue.**

- **Preferred:** use GitHub's **Report a vulnerability** button on the
  [Security tab](https://github.com/FullstackRakibul/1share/security/advisories/new).
- **Or by email:** rakibul.979.hasan@gmail.com

Please include the 1share version, the systems involved (and which was host and which was
guest), and the steps to reproduce. A proof of concept helps but isn't required.

## In scope

- The handshake and encryption (Noise `NNpsk0`, the Argon2id key derivation).
- Authentication with the shared password: connecting, or staying connected, without it.
- Discovery spoofing: a fake host on the network (mDNS) that tricks a guest into connecting
  or leaking anything.
- Anything that lets someone on the local network inject input into, or read input or
  clipboard contents from, a computer running 1share.
- Installer issues: the Windows installer, the macOS app bundle, the .deb / .rpm / AppImage
  (for example wrong file permissions, the firewall rule, the udev rule).

## Out of scope

- Attacks that need administrator / root access, or the user's own account, on a computer
  that runs 1share.
- Weak passwords chosen by the user.
- The documented plain-text fallback when no system keychain is available (see the README's
  Security section).

## What to expect

1share is maintained by one person in their own time, so the timeline is honest rather than
fast:

- **Within 7 days:** acknowledgement that the report arrived.
- **Within 30 days:** a fix, or an explanation of the plan or of why it isn't treated as a
  vulnerability.

You'll be kept up to date along the way, and credited in the release notes if you want to be.

Please don't disclose the problem publicly until a fixed version has been released.
