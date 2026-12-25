<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/marks/symbol-light.svg">
    <img src="brand/marks/symbol-dark.svg" alt="" width="88">
  </picture>
</p>

<h1 align="center">Gume</h1>

<p align="center">
  A free, open-source video editor for Windows, macOS, Linux and Android.<br>
  No account, no watermark, and your videos stay on your device.
</p>

<p align="center">
  <a href="https://github.com/gume-app/gume/releases"><strong>Download</strong></a> ·
  <a href="https://github.com/gume-app/gume/issues">Report a problem</a> ·
  <a href="README.pt-BR.md">Português</a>
</p>

![The Gume editor, with the library, the preview, the inspector and the timeline](apps/desktop/packaging/windows/store/listing/1-editor-dark.png)

## Download

The [newest version](https://github.com/gume-app/gume/releases) is at the top of the list of releases, with its files under "Assets".

Gume was called OpenCut Desktop until version 0.12. It opens the same projects, and its first start brings
over your recent projects and speech models.

| System | Needs | File |
| --- | --- | --- |
| Windows | Windows 10 or 11, 64-bit | `…-setup.exe`, or the portable `.zip` |
| macOS | macOS 11 or newer, Apple silicon or Intel | `.dmg` |
| Linux | 64-bit, glibc 2.35 or newer, Vulkan | `.tar.gz` |
| Android (preview) | Android 10 or newer | `.apk` |

The files are not signed by Apple or Microsoft yet, so the system may warn you the first time.
The notes of each version explain how to open them.

## What it does

- **Timeline** with as many video, photo, text and audio tracks as you need: cut, trim, drag, snap, move several clips at once and undo.
- **Automatic captions** in 30 languages, made on your own computer, with ready-made looks and the spoken word highlighted.
- **Looks**: 13 effects, 21 filters, masks, crop, blend modes, 11 transitions, green or blue screen removal, and background removal without one.
- **Motion**: keyframes, animations in, out and in a loop, speed from 0.25× to 4×, backwards and freeze frames.
- **Sound**: noise reduction, even loudness, equalizer, voice effects, fades, voice-over, and music that lowers under a voice.
- **Cut pauses**: finds the silences in a talk and takes them out of every track at once.
- **Your own assistant**: Claude, ChatGPT and others on your computer can cut, caption, reframe and export for you, if you turn it on.
- **Export** to MP4 up to 4K, GIF, sound only, or a picture.

The Android app is a preview and does not have all of this yet: see [its README](apps/android/README.md).

## Privacy

Editing, captions and export happen on your device. The app goes online only to look for new versions
and to download what you ask for, such as a speech model. Read the
[privacy page](PRIVACY.md).

## How it is built

Everything is Rust, except the Android screens, which are Kotlin.

| Folder | What is in it |
| --- | --- |
| [`crates/editor`](crates/editor) | The engine: tracks, effects, captions, sound and export |
| [`crates/media`](crates/media) | Reading and writing media with FFmpeg |
| [`apps/desktop`](apps/desktop) | The desktop app, built with [GPUI](https://www.gpui.rs) |
| [`apps/assistant`](apps/assistant) | What assistants start to reach the open editor (MCP) |
| [`apps/android`](apps/android) | The Android app, over the same engine |
| [`site`](site) | The download page |

To run the desktop app, install [proto](https://moonrepo.dev/proto) and, from this folder:

```sh
proto use                                # the pinned Rust, bun and moon
bun run crates/media/setup/setup.ts      # FFmpeg for your system
export FFMPEG_DIR=$PWD/.cache/media/ffmpeg-8.1.3-linux-x86_64   # your system's folder
moon run desktop:dev
```

[`apps/desktop/README.md`](apps/desktop/README.md) has what each system needs, and
[`apps/android/README.md`](apps/android/README.md) covers the Android app.

## Contributing

Found a problem or have an idea? [Open an issue](https://github.com/gume-app/gume/issues). For a
bigger change, open the issue before writing the code. For a security problem, use a
[private report](https://github.com/gume-app/gume/security/advisories/new).

## License

[MIT](LICENSE). This is an independent project. It started from the code of
[OpenCut-app/OpenCut](https://github.com/OpenCut-app/OpenCut), also MIT, and is not affiliated with it.
FFmpeg is included under the LGPL 2.1.
