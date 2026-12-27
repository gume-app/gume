#!/bin/bash
# Runs the app on this Mac, without Xcode: a Mac Catalyst build for trying
# screens out. Not for shipping, and no test of iOS itself.
#
#   cargo rustc --release -p gume-ios --lib --crate-type cdylib
#   FFMPEG_DIR=<ffmpeg for this Mac> apps/ios/try-on-mac.sh [open]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
app=$here/build/Gume.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"

# The same code runs in both: only the label says it is for macOS.
relabel() {
  xcrun vtool -set-build-version maccatalyst 16.0 16.0 -replace -output "$2" "$1" 2>/dev/null
  codesign --force --sign - "$2" 2>/dev/null
}
engine=$app/Contents/Frameworks/libgume_ios.dylib
relabel "${CARGO_TARGET_DIR:-$root/target}/release/libgume_ios.dylib" "$engine"
install_name_tool -id @rpath/libgume_ios.dylib "$engine" 2>/dev/null
codesign --force --sign - "$engine" 2>/dev/null
for library in "$FFMPEG_DIR"/lib/lib*.dylib; do
  name=$(basename "$library")
  [[ $name =~ ^lib[a-z]+\.[0-9]+\.dylib$ ]] && relabel "$library" "$app/Contents/Frameworks/$name"
done

sdk=$(xcrun --show-sdk-path)
support=$sdk/System/iOSSupport
xcrun swiftc -O -parse-as-library -target x86_64-apple-ios16.0-macabi -sdk "$sdk" \
  ${MODULE_CACHE:+-module-cache-path "$MODULE_CACHE"} \
  -Fsystem "$support/System/Library/Frameworks" -I "$support/usr/lib/swift" -L "$support/usr/lib/swift" \
  -I "$here/rust/include" "$engine" -Xlinker -rpath -Xlinker @executable_path/../Frameworks \
  $(find "$here/Gume" -name '*.swift') -o "$app/Contents/MacOS/Gume"

find "$here/Gume/Resources" -maxdepth 2 -type f \( -name '*.json' -o -name '*.txt' -o -name '*.ttf' \) \
  -not -path '*.xcassets*' -exec cp {} "$app/Contents/Resources/" \;
cp -R "$here"/Gume/Resources/*.lproj "$app/Contents/Resources/"
plist=$app/Contents/Info.plist
version=$(sed -n 's/^MARKETING_VERSION *= *//p' "$here/Gume.xcconfig")
cp "$here/Info.plist" "$plist"
/usr/libexec/PlistBuddy -c 'Add :CFBundleIdentifier string io.github.gumeapp.gume.catalyst' \
  -c 'Add :CFBundleExecutable string Gume' -c 'Add :CFBundleName string Gume iOS' \
  -c 'Add :CFBundlePackageType string APPL' -c "Add :CFBundleShortVersionString string $version" \
  -c 'Add :CFBundleVersion string 1' -c 'Add :LSMinimumSystemVersion string 13.0' \
  -c 'Add :CFBundleDevelopmentRegion string en' \
  -c 'Add :UIDeviceFamily array' -c 'Add :UIDeviceFamily:0 integer 2' \
  -c 'Add :NSPhotoLibraryAddUsageDescription string Gume saves the videos you export to Photos.' \
  -c 'Add :NSMicrophoneUsageDescription string Gume records your voice over the video.' "$plist"
# In a sandbox, always: outside one, the app's folders are the person's own.
rights=$here/build/try.entitlements
cat > "$rights" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>com.apple.security.app-sandbox</key><true/>
<key>com.apple.security.files.user-selected.read-write</key><true/>
<key>com.apple.security.network.client</key><true/>
<key>com.apple.security.device.audio-input</key><true/>
<key>com.apple.security.personal-information.photos-library</key><true/>
</dict></plist>
PLIST
codesign --force --sign - --entitlements "$rights" "$app"
echo "$app"
if [ "${1:-}" = open ]; then open "$app"; fi
