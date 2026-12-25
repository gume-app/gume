# OpenCut for Android

A CapCut-style editor for phones on the same Rust engine as the desktop app
(`crates/editor`, reached over JNI from `apps/android/rust`). The UI is
Kotlin + Jetpack Compose.

**Preview**, for Android 10 and up. In English and Brazilian Portuguese. What it does today:

- **Projects**: saved by themselves in the app, with a picture and length on the home screen; rename,
  duplicate, delete. Files no project uses any more are deleted.
- **Media**: videos, photos and sounds from the phone, several at a time; a library to reuse, rename,
  replace and find lost files.
- **Timeline**: main track, overlay, audio, text and caption tracks. Drag to scrub, pinch to zoom, trim by
  the edges, hold to move clips, keyframes and whole tracks, snapping, selecting several; tracks can be
  hidden, muted, locked, named and reordered.
- **Clips**: split, cut before or after the playhead, copy, paste, duplicate, speed (pitch kept, or only the
  picture's), reverse, freeze frame, replace, detach audio, lift to an overlay.
- **Picture**: filters, colour, effects, position, crop, masks, green screen, blending, backgrounds,
  animations, keyframes, transitions. Things are moved, resized and turned on the preview.
- **Remove background**: keeps the people and clears the rest, with a colour, a blur or another video behind. Fast works at once;
  Fine, for exports, is downloaded once (25 MB).
- **Tall and wide videos**: the preview takes the room each shape needs; full screen turns the phone for wide ones; clips of
  another shape are fitted, filled or given a blurred background in one tap; a guide shows what TikTok, Reels and Shorts cover.
- **Sound**: volume, fades, noise reduction, even loudness, equalizer, voice effects, pan, beats, lowering
  music under voices, voice-over.
- **Text**: texts, shapes and captions with styles, templates and animations; **auto captions** on the
  phone (whisper.cpp, the model is downloaded once), find and replace, SRT in and out.
- **Export** to the gallery, the whole video or a part: MP4 (H.264, or HEVC where the phone can), sound
  only (M4A, WAV), GIF, or one frame as PNG.

Not there yet: exporting goes on only while the system keeps the app alive (there is no notification or
service for it), and editing in landscape and tablet layouts.

## Building

For Google Play, see [store/PASSO-A-PASSO.md](store/PASSO-A-PASSO.md) (in Portuguese). The app's name, id and links are
set in `gradle.properties`. When `Cargo.lock` changes, `tools/rust-licences.py` updates the licences in the About screen.

Needs the Android SDK and NDK, Java 17+, Rust with the `aarch64-linux-android` and
`x86_64-linux-android` targets, [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk), and bun.

```sh
apps/android/build-android.sh debug                 # both ABIs
ABIS=x86_64 apps/android/build-android.sh debug     # emulator only
adb install apps/android/app/build/outputs/apk/debug/app-debug.apk
```

The first build compiles FFmpeg for each ABI (`crates/media/setup/setup.ts --target android-…`).
Releases ship a debug-signed APK until there is a release key. That key changes with every release
build, so uninstall the app (which deletes its projects) before installing another release.
