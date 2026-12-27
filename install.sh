#!/bin/sh
# Builds ratdws and installs it for the current user. Uses sudo only with --udev.
set -eu
cd "$(dirname "$0")"
PATH="$PATH:$HOME/.cargo/bin"
cargo build --release
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$bin" "$apps"
install -m 755 target/release/ratdws "$bin/ratdws"
sed "s|^Exec=.*|Exec=\"$bin/ratdws\"|" dist/ratdws.desktop > "$apps/ratdws.desktop"
echo "Installed $bin/ratdws and a launcher called Mad Catz R.A.T."
if [ "${1:-}" = "--udev" ]; then
    sudo install -m 644 dist/70-ratdws.rules /etc/udev/rules.d/70-ratdws.rules
    sudo udevadm control --reload
    sudo udevadm trigger --subsystem-match=hidraw
    echo "Installed the udev rule. Unplug the mouse or dongle and plug it in again."
fi
