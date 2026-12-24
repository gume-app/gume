OpenCut desktop app, built with GPUI (100% Rust), decoding with FFmpeg.

**New in this version**
- **A new interface**: dark theme (light and system too), icons, a start screen, resizable panels, and
  a full-screen preview (F). Freeze frame is now Shift+F.
- **Library**: media, sounds, text styles, shapes, captions, effects, filters and transitions, with
  previews on your own picture. Click or drag them to the timeline.
- **Timeline**: pictures along the clips, several clips selected and moved together, clips dragged
  between tracks, and tracks to lock, hide, mute, rename and reorder.
- **13 effects, 21 filters**, masks, crop, blend modes, animations in, out and in a loop, and blurred or
  colored backgrounds.
- **Keyframes** for scale, position, rotation, opacity and volume, and clips played **backwards**.
- **Text**: your computer's fonts, outline, shadow, 16 looks, 8 caption templates, animations, the spoken
  word highlighted, find and replace.
- **Sound**: noise reduction, even loudness, voice effects, equalizer, panning, beat markers,
  voice-over recording, and volume per track.
- **Export** a part of the timeline, a GIF, only the sound (M4A, WAV) or the current frame (PNG); HEVC
  where the system can encode it.

This is the first version with the new interface. Voice-over recording and the sound effects have had
little testing with real microphones and recordings: please report what sounds wrong.

Projects saved by this version don't open in older ones; older projects open here.

**Everything it does** (the timeline works like CapCut's)
- **Projects**: save and open `.opencut` projects, recent projects, autosave with recovery, and relinking
  media that moved. OpenCut tells you when a new version is out.
- **Format**: 16:9, 9:16 (TikTok/Reels/Shorts), 1:1, 4:5, 4:3 or original; clips fit or fill the frame.
- **Tracks**: overlay videos and photos, and audio tracks for music and narration, with volume per clip
  and mute per track. Snap and waveforms on the timeline.
- **Speed** 0.25×–4× per clip (the voice keeps its pitch), **fade in/out**, and **auto-duck** to lower
  music under a voice.
- **Text and captions**: style several at once; import and export `.srt`.
- **Auto captions** in 30 languages, from all tracks, one track or one clip. Runs on your computer;
  download a speech model (82, 264 or 539 MB) once.
- **Remove background**: keeps the people and clears what is behind them, without a green screen. Runs on
  your computer; the finer quality downloads a model (25 MB) once.
- **Photos**, green or blue screen removal, freeze frames, transitions, and detaching a video's sound.
- **Undo / redo** for everything.
- **Export**: MP4 up to 4K, choosing frame rate and quality, with the expected file size.

**Downloads**
- **Windows 10/11** (x64): run `OpenCut-…-setup.exe` (no administrator rights needed); or the portable
  `.zip`: unzip the whole folder and run `OpenCut.exe`
- **macOS 11+** (Apple silicon + Intel): open the `.dmg` and drag OpenCut onto Applications
- **Linux** (x86_64, glibc 2.35 or newer, Vulkan): unpack the `.tar.gz` and run `./install.sh`, or start
  `./opencut-desktop` straight from the folder
- **Android 10+** (early preview; exporting is still being checked on some phones):
  `OpenCut-…-android.apk`. Before installing a later version you will have to uninstall this one, which
  deletes the projects in the app: the signing key still changes between versions.

These builds are not code-signed yet.
- macOS: right-click OpenCut.app → Open the first time, or run `xattr -cr /Applications/OpenCut.app`.
- Windows: in the SmartScreen prompt choose "More info" → "Run anyway".

The background removal models (MediaPipe selfie segmentation by Google, and MODNet) are under Apache 2.0:
see Licences in the project menu.

FFmpeg is included under the LGPL 2.1 (licence and build recipe in the app's FFmpeg folder). On Linux,
the first export downloads the OpenH264 Video Codec provided by Cisco Systems, Inc.
