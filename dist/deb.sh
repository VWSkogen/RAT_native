#!/bin/sh
# Builds target/package/ratnative_VERSION_amd64.deb. Needs Docker.
# Debian package names must be lower case. The package was called ratdws up to version 1.1.0.
set -eu
cd "$(dirname "$0")/.."
if [ "${1:-}" != --in-container ]; then
    dist/compile.sh
    exec docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/src:ro" -v "$PWD/target/package:/out" \
        rust:1.89-bullseye /src/dist/deb.sh --in-container
fi

# From here on this runs in the container, so the package is put together in a fresh directory.
umask 022
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dir=$(mktemp -d)
chmod 755 "$dir"
install -Dm 755 /out/build/release/ratNative "$dir/usr/bin/ratNative"
install -Dm 644 dist/70-ratNative.rules "$dir/usr/lib/udev/rules.d/70-ratNative.rules"
install -Dm 644 dist/ratNative.svg "$dir/usr/share/icons/hicolor/scalable/apps/ratNative.svg"
install -Dm 644 README.md "$dir/usr/share/doc/ratnative/README.md"
install -Dm 644 LICENSE "$dir/usr/share/doc/ratnative/copyright"
install -Dm 644 /out/THIRD-PARTY-LICENCES.txt "$dir/usr/share/doc/ratnative/THIRD-PARTY-LICENCES.txt"
mkdir -p "$dir/usr/share/applications" "$dir/DEBIAN"
sed 's/^Icon=.*/Icon=ratNative/' dist/ratNative.desktop > "$dir/usr/share/applications/ratNative.desktop"

# The window libraries are loaded at run time, so tools such as dpkg-shlibdeps do not find them.
cat > "$dir/DEBIAN/control" <<EOF
Package: ratnative
Version: $version
Architecture: amd64
Maintainer: VWSkogen <22544629+VWSkogen@users.noreply.github.com>
Installed-Size: $(du -sk --apparent-size "$dir/usr" | cut -f1)
Depends: libc6 (>= 2.29), libgcc-s1, libegl1, libgl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Conflicts: ratdws
Replaces: ratdws
Recommends: udev, xdg-desktop-portal | zenity
Section: utils
Priority: optional
Homepage: https://github.com/VWSkogen/RAT_native
Description: configure Mad Catz R.A.T. DWS, 6, 6+ and 8+ mice
 Sets buttons, macros, DPI, polling rate, lighting and the other settings
 stored on the mouse, from a window or the command line. Includes a udev rule
 that lets the logged-in user configure the mouse without root.
 .
 It was written by Claude Opus, an AI model, after analysing the Windows
 software with REA. It is unofficial, not made or supported by Mad Catz.
EOF

# Apply the udev rule to a mouse that is already plugged in. There may be no udev, as in a container.
cat > "$dir/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = configure ] && command -v udevadm >/dev/null; then
    udevadm control --reload || true
    udevadm trigger --subsystem-match=hidraw || true
fi
EOF
cat > "$dir/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = remove ] && command -v udevadm >/dev/null; then
    udevadm control --reload || true
fi
EOF
chmod 755 "$dir/DEBIAN/postinst" "$dir/DEBIAN/postrm"

dpkg-deb --root-owner-group -Zxz --build "$dir" "/out/ratnative_${version}_amd64.deb"
