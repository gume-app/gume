#!/bin/bash
# Builds the engine and FFmpeg for the app, into apps/ios/Engine/<sdk>, where
# the Xcode project looks for them:
#
#   apps/ios/build-engine.sh iphonesimulator   # this Mac's simulators
#   apps/ios/build-engine.sh iphoneos          # iPhones and iPads
#
# Needs Xcode, bun, nasm on an Intel Mac, and the Rust target it names.
# FFmpeg becomes a framework for each library: the App Store takes nothing
# else, and they stay apart from the app, as the LGPL asks.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
sdk=${1:-iphonesimulator}

case "$sdk-$(uname -m)" in
  iphoneos-*) platform=ios-aarch64 target=aarch64-apple-ios name=iPhoneOS ;;
  iphonesimulator-arm64) platform=iossim-aarch64 target=aarch64-apple-ios-sim name=iPhoneSimulator ;;
  iphonesimulator-x86_64) platform=iossim-x86_64 target=x86_64-apple-ios name=iPhoneSimulator ;;
  *) echo "unknown SDK $sdk" >&2; exit 1 ;;
esac

export IPHONEOS_DEPLOYMENT_TARGET=16.0
# whisper.cpp must not be tuned to the processor of the one that builds it.
export GGML_NATIVE=OFF
# For FFmpeg's bindings.
SDKROOT=$(xcrun --sdk "$sdk" --show-sdk-path)
export SYSROOT=$SDKROOT
# Rust's build programs run on this Mac: they mustn't see iOS's.
unset SDKROOT

version=$(sed -n 's/.*"version": *"\(.*\)".*/\1/p' "$root/crates/media/setup/ffmpeg.json" | head -1)
(cd "$root" && bun run crates/media/setup/setup.ts --target "$platform")
export FFMPEG_DIR=$root/.cache/media/ffmpeg-$version-$platform

(cd "$root" && cargo build --locked --release -p gume-ios --target "$target")
out=$here/Engine/$sdk
rm -rf "$out"
mkdir -p "$out"
cp "${CARGO_TARGET_DIR:-$root/target}/$target/release/libgume_ios.a" "$out/"

libraries=(avcodec avformat avutil swresample swscale)
for library in "${libraries[@]}"; do
  framework=$out/$library.framework
  mkdir -p "$framework"
  cp -L "$FFMPEG_DIR/lib/lib$library.dylib" "$framework/$library"
  chmod u+w "$framework/$library"
  strip -x "$framework/$library"
  install_name_tool -id "@rpath/$library.framework/$library" "$framework/$library"
  for other in "${libraries[@]}"; do
    # With the number of its version: @rpath/libavutil.60.dylib.
    asked=$(otool -L "$framework/$library" | awk -v name="@rpath/lib$other." 'index($1, name) == 1 {print $1}')
    [ -z "$asked" ] || install_name_tool -change "$asked" "@rpath/$other.framework/$other" "$framework/$library"
  done
  # Changing it broke the signature the linker gives; Xcode signs it again.
  codesign --force --sign - "$framework/$library"
  cat > "$framework/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>org.ffmpeg.$library</string>
  <key>CFBundleName</key><string>$library</string>
  <key>CFBundleExecutable</key><string>$library</string>
  <key>CFBundlePackageType</key><string>FMWK</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>MinimumOSVersion</key><string>16.0</string>
  <key>CFBundleSupportedPlatforms</key><array><string>$name</string></array>
</dict>
</plist>
PLIST
done
cp "$FFMPEG_DIR/BUILD.md" "$out/FFmpeg-BUILD.md"
du -sh "$out"/*
