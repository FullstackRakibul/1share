#!/bin/bash
# Installs kvmshare to /usr/local/bin so you can run `kvmshare` from Terminal.
# Usage:  bash install-mac.sh
set -e
DIR="$(cd "$(dirname "$0")" && pwd)"
if [ ! -f "$DIR/kvmshare" ]; then
  echo "kvmshare binary not found next to this script." >&2
  exit 1
fi
echo "Installing kvmshare (your Mac password may be asked)..."
sudo mkdir -p /usr/local/bin
sudo cp "$DIR/kvmshare" /usr/local/bin/kvmshare
sudo chmod 755 /usr/local/bin/kvmshare
# Downloaded files are quarantined by macOS; this tool is unsigned, so lift it.
sudo xattr -d com.apple.quarantine /usr/local/bin/kvmshare 2>/dev/null || true
echo
echo "Done. Next:"
echo "  1. System Settings > Privacy & Security > Accessibility: turn ON 'Terminal'."
echo "     (If this Mac is the HOST, also turn ON Terminal under 'Input Monitoring'.)"
echo "  2. Quit Terminal (Cmd+Q), open it again, and run:  kvmshare"
