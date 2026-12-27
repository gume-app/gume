# Gume for iPhone and iPad

A SwiftUI app, from iOS 16 on, over the engine of the other Gumes (`crates/editor`, `crates/media`). It talks to it with the
same JSON commands as the Android app: `rust/` adds the C functions in `rust/include/gume.h`.

| Folder | What it holds |
|---|---|
| `Gume/Core` | The open edit (`Editor.swift`), files, sound, projects |
| `Gume/Views`, `Gume/Panels` | Screens and tool panels |
| `Gume/Resources` | Words in English and Portuguese, icon, licences |
| `GumeUITests` | A whole edit, from Photos to Photos |
| `store` | What the App Store needs, in Portuguese; start at `PASSO-A-PASSO.md` |

## Build

Needs Xcode 26 or later, bun, Rust and the target `build-engine.sh` names.

```sh
apps/ios/build-engine.sh iphonesimulator
open apps/ios/Gume.xcodeproj
```

FFmpeg is built from source the first time. Run it again when Rust code changes. `.github/workflows/ios.yml` does the same on
GitHub, goes through an edit in an iPhone and an iPad simulator, and keeps the pictures and the exported videos.

## Without Xcode

- `check.sh` checks the types of all the Swift code in seconds.
- `try-on-mac.sh` runs the app on a Mac, always in a sandbox. It is not a test of iOS.

## After changing

- Words of the engine: `tools/words.py`. Text on screen: `Gume/Resources/pt.lproj/Localizable.strings`.
- `Cargo.lock`: `tools/rust-licences.py`.
- Store texts: `tools/check-listing.py`.
