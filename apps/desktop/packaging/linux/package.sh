#!/bin/sh
# Packs the built app: package.sh <binary> <ffmpeg dir> <version> <output dir>
set -eu
binary=$1 ffmpeg=$2 version=$3 out=$4
here=$(cd "$(dirname "$0")" && pwd)
app="$out/OpenCut"

rm -rf "$app"
mkdir -p "$app/FFmpeg"
cp "$binary" "$app/opencut-desktop"
# What assistants start to reach the open editor, built beside it.
cp "$(dirname "$binary")/gume-assistant" "$app/gume-assistant"
strip "$app/opencut-desktop" "$app/gume-assistant"
# The FFmpeg libraries the app links, under the names it looks for.
for name in $(readelf -d "$binary" | sed -n 's/.*(NEEDED).*\[\(lib\(av\|sw\)[^]]*\)\]/\1/p'); do
  cp -L "$ffmpeg/lib/$name" "$app/$name"
done
cp "$ffmpeg/COPYING.LGPLv2.1" "$ffmpeg/LICENSE.md" "$ffmpeg/BUILD.md" "$app/FFmpeg/"
cp "$here/app.opencut.OpenCut.desktop" "$here/opencut.xml" "$here/install.sh" "$app/"
cp "$here/../icon-512.png" "$app/opencut.png"
chmod +x "$app/install.sh"
# Everything must resolve from the folder itself.
if env -u LD_LIBRARY_PATH ldd "$app/opencut-desktop" | grep "not found"; then
  exit 1
fi
tar -C "$out" -czf "$out/OpenCut-$version-linux-x86_64.tar.gz" OpenCut
