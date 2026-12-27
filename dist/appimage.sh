#!/bin/sh
# Builds target/package/ratdws-VERSION-x86_64.AppImage. Needs Docker and curl.
set -eu
cd "$(dirname "$0")/.."
out=target/package
tools=$out/tools
mkdir -p "$tools"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

fetch() { # URL FILE SHA256
    echo "$3  $2" | sha256sum -c --status 2>/dev/null || curl -fsSL -o "$2" "$1"
    echo "$3  $2" | sha256sum -c --quiet
}
fetch https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    "$tools/appimagetool" ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 &
tool=$!
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    "$tools/runtime" 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d &
runtime=$!

dist/compile.sh
wait $tool
wait $runtime
chmod +x "$tools/appimagetool"

dir=$out/AppDir
install -Dm 755 "$out/build/release/ratdws" "$dir/usr/bin/ratdws"
install -Dm 644 dist/70-ratdws.rules "$dir/usr/share/ratdws/70-ratdws.rules"
install -m 644 dist/ratdws.svg "$dir/ratdws.svg"
sed 's/^Icon=.*/Icon=ratdws/' dist/ratdws.desktop > "$dir/ratdws.desktop"
ln -sfn usr/bin/ratdws "$dir/AppRun"
ARCH=x86_64 "$tools/appimagetool" --appimage-extract-and-run --no-appstream \
    --runtime-file "$tools/runtime" "$dir" "$out/ratdws-$version-x86_64.AppImage"
