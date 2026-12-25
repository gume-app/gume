#!/usr/bin/env bash
# Fails when a native library can't load on a phone with 16 KB memory pages,
# which Google Play requires: every LOAD segment must be aligned to 0x4000.
#
#   apps/android/check-pages.sh <file.so | app.apk | app.aab>...
#
# Needs ANDROID_NDK_HOME (llvm-readelf), and unzip for an APK or AAB.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: $0 <file.so | app.apk | app.aab>..." >&2; exit 2; }
readelf="$(ls "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-readelf | head -1)"
unpacked="$(mktemp -d)"
trap 'rm -rf "$unpacked"' EXIT
bad=0

check() { # <file> <name to show>
  local headers aligns align
  headers="$("$readelf" -lW "$1")"
  aligns="$(echo "$headers" | awk '$1 == "LOAD" { print $NF }')"
  [ -n "$aligns" ] || { echo "$2: no LOAD segments" >&2; bad=1; return; }
  for align in $aligns; do
    if [ $((align)) -lt $((0x4000)) ]; then
      echo "$2: LOAD segment aligned to $align, needs 0x4000" >&2
      bad=1
      return
    fi
  done
}

for file in "$@"; do
  case "$file" in
    # A package also holds the libraries that dependencies bring.
    *.apk | *.aab)
      rm -rf "${unpacked:?}"/*
      unzip -q "$file" '*.so' -d "$unpacked"
      while IFS= read -r lib; do
        check "$lib" "$(basename "$file"): ${lib#"$unpacked"/}"
      done < <(find "$unpacked" -name '*.so')
      ;;
    *) check "$file" "$file" ;;
  esac
done
exit "$bad"
