#!/bin/sh
# Builds ratNative and installs it for the current user. Uses sudo only with --udev.
set -eu
cd "$(dirname "$0")"
PATH="$PATH:$HOME/.cargo/bin"
cargo build --release
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$bin" "$apps"
install -m 755 target/release/ratNative "$bin/ratNative"
sed "s|^Exec=.*|Exec=\"$bin/ratNative\"|" dist/ratNative.desktop > "$apps/ratNative.desktop"
if [ -e "$bin/ratdws" ] || [ -e "$apps/ratdws.desktop" ]; then
    echo "This program used to be called ratdws. You can delete $bin/ratdws and $apps/ratdws.desktop."
fi
echo "Installed $bin/ratNative and a launcher called Mad Catz R.A.T."
if [ "${1:-}" = "--udev" ]; then
    sudo install -m 644 dist/70-ratNative.rules /etc/udev/rules.d/70-ratNative.rules
    sudo udevadm control --reload
    sudo udevadm trigger --subsystem-match=hidraw
    echo "Installed the udev rule. Unplug the mouse or dongle and plug it in again."
fi
