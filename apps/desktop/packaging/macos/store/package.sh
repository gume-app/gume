#!/bin/bash
# Puts together the Mac App Store's Gume.app, in its sandbox.
#
#   package.sh <version> <folder> <program> [<program for the other processor>]
#
# <program> is gume-desktop built with `--features mac-store`, beside the
# FFmpeg of its processor: FFMPEG_DIR (and FFMPEG_DIR_2 for the other).
#
# Without anything else the app is signed "ad hoc": it runs on this Mac, in
# the real sandbox, but the store doesn't take it. For the store:
#   APP_CERTIFICATE        "Apple Distribution: …", in the keychain
#   INSTALLER_CERTIFICATE  "3rd Party Mac Developer Installer: …"
#   PROFILE                the .provisionprofile of the app
#   BUILD                  a number higher than the last one sent
# The identifier is the store's, not the one of the Gume on GitHub. BUNDLE_ID
# gives it another, to try it beside an installed Gume.
set -euo pipefail

version=$1 out=$2 first=$3 second=${4:-}
here=$(cd "$(dirname "$0")" && pwd)
mac=$here/..
app=$out/Gume.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"

together() { # <to> <file> [<file for the other processor>]
  if [ -n "${3:-}" ]; then lipo -create -output "$1" "$2" "$3"; else cp "$2" "$1"; fi
}

program=$app/Contents/MacOS/gume-desktop
together "$program" "$first" "$second"
for library in "$FFMPEG_DIR"/lib/lib*.dylib; do
  # Only the name the app asks for (libavcodec.62.dylib), not the links to it.
  name=$(basename "$library")
  [[ $name =~ ^lib[a-z]+\.[0-9]+\.dylib$ ]] || continue
  together "$app/Contents/Frameworks/$name" "$library" ${second:+"$FFMPEG_DIR_2/lib/$name"}
  chmod u+w "$app/Contents/Frameworks/$name"
done

# Where FFmpeg was on the machine that built this is nobody's business.
otool -l "$program" | awk '/LC_RPATH/ {on = 1} on && $1 == "path" {print $2; on = 0}' | sort -u |
  while read -r path; do
    case $path in @*) ;; *) install_name_tool -delete_rpath "$path" "$program" 2>/dev/null ;; esac
  done

# GPUI names two cursors that are Apple's own, and the store refuses apps with
# such names. This version never asks for them (see preview/grab.rs), so the
# names can go.
perl -pi -e 's/_(windowResizeNorth(?:West|East)South(?:East|West)Cursor)/x$1/g' "$program"
if nm -u "$program" | grep -E '_CGS|_SLS' || strings -a "$program" | grep -E '^_windowResize'; then
  echo "Apple's own functions are still named in the app" >&2
  exit 1
fi

mkdir -p "$app/Contents/Resources/FFmpeg"
cp "$FFMPEG_DIR"/{COPYING.LGPLv2.1,LICENSE.md,BUILD.md} "$app/Contents/Resources/FFmpeg/"
cp "$mac/icon.icns" "$app/Contents/Resources/icon.icns"
plist=$app/Contents/Info.plist
sed "s/__VERSION__/$version/g" "$mac/Info.plist" > "$plist"
/usr/libexec/PlistBuddy \
  -c 'Set :CFBundleIdentifier app.gume.studio' \
  -c "Set :CFBundleVersion ${BUILD:-$version}" \
  -c 'Add :LSApplicationCategoryType string public.app-category.video' \
  -c 'Add :CFBundleSupportedPlatforms array' \
  -c 'Add :CFBundleSupportedPlatforms:0 string MacOSX' \
  -c 'Delete :CFBundleDocumentTypes:0:CFBundleTypeExtensions:1' \
  "$plist"

if [ -n "${BUNDLE_ID:-}" ]; then
  /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $BUNDLE_ID" -c "Set :CFBundleName Gume Teste" "$plist"
fi

identity=${APP_CERTIFICATE:--}
entitlements=$here/Gume.entitlements
if [ -n "${PROFILE:-}" ]; then
  cp "$PROFILE" "$app/Contents/embedded.provisionprofile"
  # The store wants the app's whole name among them, as the profile has it.
  entitlements=$(mktemp)
  cp "$here/Gume.entitlements" "$entitlements"
  allowed=$(security cms -D -i "$PROFILE")
  for key in com.apple.application-identifier com.apple.developer.team-identifier; do
    value=$(/usr/libexec/PlistBuddy -c "Print :Entitlements:$key" /dev/stdin <<< "$allowed")
    /usr/libexec/PlistBuddy -c "Add :$key string $value" "$entitlements"
  done
fi
xattr -cr "$app"
codesign --force --sign "$identity" "$app"/Contents/Frameworks/*.dylib
codesign --force --sign "$identity" --entitlements "$entitlements" "$app"
codesign --verify --deep --strict "$app"

if [ -n "${INSTALLER_CERTIFICATE:-}" ]; then
  productbuild --component "$app" /Applications --sign "$INSTALLER_CERTIFICATE" "$out/Gume-$version-mac-store.pkg"
fi
echo "$app"
