#!/usr/bin/env bash
# Builds the Android app: the Rust engine and FFmpeg for each ABI, copied
# into app/src/main/jniLibs, then the APK with Gradle.
#
#   apps/android/build-android.sh            # release APK (debug-signed)
#   apps/android/build-android.sh debug      # debug APK
#   apps/android/build-android.sh bundle     # AAB for Google Play: needs the release key
#   ABIS="x86_64" apps/android/build-android.sh debug   # emulator only
#   SKIP_NATIVE=1 apps/android/build-android.sh bundle  # with the libraries already in jniLibs
#
# Needs the Android SDK + NDK, Rust targets aarch64-linux-android and
# x86_64-linux-android, cargo-ndk, and bun (for the FFmpeg setup).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
variant="${1:-release}"
abis="${ABIS:-arm64-v8a x86_64}"

default="$HOME/Android/Sdk"; [ -d "$default" ] || default="$HOME/Library/Android/sdk"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$default}}"
export ANDROID_HOME="$sdk"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$sdk"/ndk/* | sort | tail -1)}"
# whisper.cpp's CMake needs to be told where the NDK is.
export CMAKE_ANDROID_NDK="$ANDROID_NDK_HOME" CMAKE_SYSTEM_VERSION=24 GGML_NATIVE=OFF
ffmpeg_version="$(sed -n 's/.*"version": *"\(.*\)".*/\1/p' "$root/crates/media/setup/ffmpeg.json" | head -1)"
host_tag="$(ls "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" | head -1)"

[ -z "${SKIP_NATIVE:-}" ] || abis=""
for abi in $abis; do
  case "$abi" in
    arm64-v8a) platform=android-aarch64; triple=aarch64-linux-android ;;
    x86_64) platform=android-x86_64; triple=x86_64-linux-android ;;
    *) echo "unknown ABI $abi" >&2; exit 1 ;;
  esac
  ffmpeg="$root/.cache/media/ffmpeg-$ffmpeg_version-$platform"
  # Also rebuilds one made before 16 KB pages: its recipe has changed.
  if [ ! -d "$ffmpeg" ] || ! "$here/check-pages.sh" "$ffmpeg"/lib/*.so; then
    bun run "$root/crates/media/setup/setup.ts" --target "$platform"
  fi

  target_upper="$(echo "$triple" | tr 'a-z-' 'A-Z_')"
  # See apps/android/rust/stub/README.md.
  export "CARGO_TARGET_${target_upper}_RUSTFLAGS=-L native=$here/rust/stub"
  FFMPEG_DIR="$ffmpeg" cargo ndk -t "$abi" --platform 24 \
    --manifest-path "$root/Cargo.toml" build --release -p opencut-android

  libs="$here/app/src/main/jniLibs/$abi"
  rm -rf "$libs" && mkdir -p "$libs"
  cp "$root/target/$triple/release/libopencut.so" "$libs/"
  cp "$ffmpeg"/lib/*.so "$libs/"
  cp "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host_tag/sysroot/usr/lib/$triple/libc++_shared.so" "$libs/"
  "$here/check-pages.sh" "$libs"/*.so
done

cd "$here"
version="${OPENCUT_VERSION:-}"
if [ "$variant" = bundle ]; then
  ./gradlew --no-daemon ${version:+-PopencutVersion=$version} :app:bundleRelease
  bundle="$here/app/build/outputs/bundle/release/app-release.aab"
  # Again on the bundle: dependencies bring libraries of their own.
  "$here/check-pages.sh" "$bundle"
  echo "Ready for the Play Console: $bundle"
  exit
fi
task="assemble$(echo "${variant:0:1}" | tr a-z A-Z)${variant:1}"
./gradlew --no-daemon ${version:+-PopencutVersion=$version} "$task"
# Again on the APK: dependencies bring libraries of their own.
"$here/check-pages.sh" app/build/outputs/apk/"$variant"/*.apk
ls -la app/build/outputs/apk/"$variant"/
