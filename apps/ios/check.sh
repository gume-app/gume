#!/bin/bash
# Checks the app's Swift without Xcode: with the Command Line Tools alone it
# is read as a Mac Catalyst app, which has the same SwiftUI and UIKit.
set -euo pipefail
cd "$(dirname "$0")"
sdk=$(xcrun --show-sdk-path)
support=$sdk/System/iOSSupport
xcrun swiftc -typecheck -parse-as-library -target x86_64-apple-ios16.0-macabi -sdk "$sdk" \
  ${MODULE_CACHE:+-module-cache-path "$MODULE_CACHE"} \
  -Fsystem "$support/System/Library/Frameworks" -I "$support/usr/lib/swift" -I rust/include \
  $(find Gume -name '*.swift')
