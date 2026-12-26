# Gume Desktop

Built with [GPUI](https://www.gpui.rs).

## Projects and updates

- **New / Open / Recent / Save** in the top bar (Cmd/Ctrl+N, O, S, Shift+S). Projects are `.gume` files (readable JSON). Media are stored by absolute and project-relative path, so a folder moved with its media still opens; files that can't be found show *Missing — Locate…* in Media.
- Unsaved work is autosaved every 30 s to the app data folder and offered back at the next launch. New/Open ask to save changes first.
- At startup the app checks this repository's releases; when a newer `desktop-v*` exists, the top bar offers to download the installer for this platform.

## Installers

The release workflow builds a macOS `.dmg` (drag Gume onto Applications) and a Windows `…-setup.exe` (Inno Setup, per-user install without admin rights, Start menu and desktop shortcuts, `.gume` file association, English/Portuguese), plus portable `.zip`s. The app icon comes from `brand/marks/icon.svg`, rendered into `packaging/`.

## Editing

The timeline works like CapCut's:

- **Media → Import media** adds videos or audio to the library and the end of the main video track (files passed on the command line open too).
- **Media library**: click it and it has the keyboard, until something else is clicked. Shift-click and Cmd/Ctrl-click select several, Cmd/Ctrl-A everything shown, Delete takes them out along with their clips, F2 renames one. Dragging one of several takes them all.
- **Tracks**: besides the main track, any number of **overlay** tracks (videos laid over the main one, with size and corner position in the inspector) and **audio** tracks (music, narration). *♪ Add music / audio* and sound-only imports land on an audio track at the playhead; *+ Overlay* / *+ Audio* on a media item put it there too. A clip that would overlap opens a new track. Each clip has a volume (0–200%), each extra track a mute button, and everything is mixed in playback, export and auto captions.
- **Format** (under the preview): Original, 16:9, 9:16, 1:1, 4:5 or 4:3. Each main-track clip can **Fit** (bars) or **Fill** (cropped) the frame, in the inspector.
- **Snap** (🧲 in the timeline toolbar, on by default): while dragging, clips, captions, texts, trims and the playhead stick to the start, the playhead and other items' edges; a yellow line shows where.
- **Waveforms** show inside audio clips and along the bottom of main-track clips with sound.
- **Speed** (inspector, any clip): 0.25× to 4×, presets or steps of 0.05. The clip keeps the same stretch of media and gets shorter when faster; the sound keeps its pitch (a WSOLA time stretch in `stretch.rs`). For a video with sound, **Only the picture** leaves the sound at its normal pace, playing forwards: a faster picture cuts its end, a slower one is silent once it is over. The clips after it stay in sync, and turning it off brings the sound back to the clip's speed, as does **Normal speed**. A 1x sound badge marks clips whose sound goes its own way.
- **Sound fades**: fade in and out per clip, up to half of what is heard, drawn as ramps on the clip. **Auto-duck** on an audio track lowers it (music) to 30% while the other tracks have sound and brings it back after.
- **Ruler**: hold the mouse on the time numbers and drag to move the playhead. **Space** plays with sound; ←/→ move 1 s (Shift: 0.1 s).
- **Move**: drag a clip to reorder it on the main track (it stays gap-free); drag captions or text to move them in time. Several selected captions move together.
- **Trim**: select a clip, caption or text and drag its edges.
- **S** (or Cmd/Ctrl-B) splits the clip under the playhead; **Backspace** deletes what is selected.
- **Transitions**: click the square on a cut between two clips. Dissolve, fade to black, flash white, wipes, slides, zoom or circle, 0.1–3 s, set in the inspector.
- **Detach audio** (Cmd/Ctrl-Shift-D, or the timeline toolbar) moves the selected video's sound to an audio track of its own, in sync, and silences the video.
- **Photos** (PNG, JPEG, WebP, BMP) work as clips of any length, on the main track or as overlays; transparency is kept.
- **Placement**: zoom, rotation, opacity, mirror and flip in the inspector's Video tab; drag the picture in the preview to move it. *Green screen* makes a plain green or blue wall see-through.
- **Remove background** (inspector, Video tab) keeps the people in a video or photo and makes the rest see-through, with no green screen: an overlay shows the tracks below, a main-track clip its background color or blur. *Edge* cuts tighter or looser and *Softness* blurs the outline. *Fast* (MediaPipe selfie segmentation) is part of the app, and the preview always uses it. *Fine* (MODNet) is better around hair and fingers and much slower; it is only used in the export, and its model (25 MB) is downloaded once into the app data folder and checked by SHA-256. The export window offers that download when a clip needs it. Everything runs on this computer.
- **Color**: ready-made filters and brightness, contrast, saturation, temperature, fade and vignette sliders (double-click a slider to reset it). *Apply to all clips* copies them everywhere.
- **Freeze (F)** holds the picture under the playhead for two seconds; trim its edges for longer. **Cmd/Ctrl-D** duplicates; **Cmd/Ctrl-C/X/V** copy, cut and paste clips, captions and text. The **?** button lists every shortcut.
- **Text**: the Text tab adds a text, title or label at the playhead. Type its words in the inspector, style it like captions, and drag it in the preview to place it.
- **Zoom**: the −/+ buttons or Cmd/Ctrl + scroll; the tracks scroll sideways.
- **Undo / redo**: Cmd/Ctrl+Z and Cmd/Ctrl+Shift+Z (or Ctrl+Y), also in the timeline toolbar. A drag or a burst of typing is one step.
- **Auto captions** (Captions tab): choose what to *listen to*, like Kdenlive's speech-to-text: all tracks as you hear them, the main track, one overlay or audio track (heard even if muted), or the selected clip. Only captions in that stretch of the timeline are replaced. It transcribes the speech into timed captions with [whisper.cpp](https://github.com/ggml-org/whisper.cpp), on this computer. Pick the spoken language (30 listed, or Auto) and a model: Faster (base, 82 MB), Better (small, 264 MB) or Best (medium, 539 MB). Each model knows every language; the models list has a Download button for the ones not on this computer yet. Models are downloaded once into the app data folder and checked by SHA-256. The result replaces the captions as one undoable step. The test that runs a real model is ignored by default: `GUME_SPEECH_FIXTURE=clip.mp4 cargo test -p gume-desktop -- --ignored transcribes`. Build it with `GGML_NATIVE=OFF` for binaries that run on other machines.
- **Export video** opens the export window: resolution (720p, 1080p, 2K, 4K or the video's own), frame rate, quality, and the expected file size. It renders the timeline to an MP4 with transitions, text and captions burned in: H.264 from the system encoder (VideoToolbox on macOS, Media Foundation on Windows) or, on Linux, Cisco's OpenH264, downloaded from Cisco on the first export and checked by SHA-256; falling back to MPEG-4 where there is none, and AAC sound. Size and frame rate follow the first clip, up to 1080p.

## Captions

The caption list, timeline and preview share one selection:

- Click selects one caption, Shift-click selects a range, Cmd/Ctrl-click adds or removes one.
- Cmd/Ctrl-A selects all, Esc clears, Backspace/Delete removes the selected captions.
- The inspector edits font size, color, bold, italic, background and position for every selected caption at once (fields that differ show as mixed).
- Import/export `.srt` from the caption list.

## Running

Rust is pinned in `.prototools` at the repo root (`proto use` installs it).

Decoding uses FFmpeg's shared libraries. Get the pinned build once (a prebuilt on Windows and Linux, built from source on macOS) and point `FFMPEG_DIR` at it:

```sh
bun run crates/media/setup/setup.ts
export FFMPEG_DIR=$PWD/.cache/media/ffmpeg-8.1.3-macos-aarch64   # your platform
```

On Windows, also put `%FFMPEG_DIR%\bin` on `PATH` and, for bindgen, set `LIBCLANG_PATH` to LLVM's `bin`.

```sh
moon run desktop:dev     # cargo run
moon run desktop:check   # cargo check
moon run desktop:build   # cargo build --release
```

Macs with only the Command Line Tools (no Xcode `metal` compiler) can build with `cargo run --features runtime-shaders`.

The first build compiles GPUI from source and takes a while. The root `Cargo.lock` is committed.

## Licences

Gume is MIT. The project menu → *Licences* shows those of the background removal models (Apache 2.0), the font (OFL) and the icons (ISC); FFmpeg's (LGPL 2.1) is in the FFmpeg folder of each package.

## Platform requirements

- **macOS**: Xcode command line tools (Metal renderer).
- **Windows**: no extra dependencies (Win32 + DirectWrite).
- **Linux**: renders via Vulkan (Blade), windows via Wayland or X11 (both enabled by default). System packages (Debian/Ubuntu names): `libvulkan1` + working Vulkan drivers, `libwayland-dev`, `libx11-xcb-dev`, `libxkbcommon-x11-dev`, `libfontconfig-dev`, plus a C toolchain and `cmake`.
- **WSL2/WSLg**: uses XWayland automatically when available. GPUI 0.2.2 requires `xdg_wm_base` v2–5, while WSLg advertises v1.

## Releases

Pushing a `desktop-v*` tag runs `.github/workflows/desktop-release.yml`, which builds a universal macOS `.app` (`.dmg`/`.zip`), a Windows `.exe` (installer/`.zip`) and a Linux `.tar.gz` (with `install.sh`), each with the FFmpeg libraries it needs, and publishes them as a GitHub release with the text of `apps/desktop/RELEASE_NOTES.md` (update it for each version). The builds are not code-signed yet.
