Gume desktop app, built with GPUI (100% Rust), decoding with FFmpeg.

**OpenCut Desktop is now called Gume.** Same project, new name, icon and address. It opens your `.opencut` projects, and
its first start brings over your recent projects, unsaved work and speech models. On Windows and Linux it takes the place
of OpenCut; on a Mac, drag OpenCut to the Trash when you are happy with Gume.

**New in 0.13.5**
- **Shortcuts in the media library**: click it, then Ctrl+A (⌘A on a Mac) selects everything there, Ctrl or Shift and a click
  select several, Delete removes them and F2 renames one. Drag several to the timeline and they go in one after the other.
  Removing a file that is in use takes its clips away too; Ctrl+Z brings it all back.

**New in 0.13.4**
- **Dragging back is far smoother**, on computers and phones: Gume gets the pictures before the playhead ready, and shows
  the nearest one until the very one is there.
- **Android**: the export screen shows the frames per second at once, 60 among the first.
- **Fixed**: the last picture of an export had no length, so a video at 60 frames a second said it had a little more.

**New in 0.13.3**
- **One bar at the top** on Mac and Windows, in place of two: the window's buttons are in Gume's own bar, and the editor
  gets the extra room.
- **Windows**: Gume is also in the [Microsoft Store](https://apps.microsoft.com/detail/9MSMQZC4QW5M), which shows no warning and
  keeps it up to date. New versions can take a few days to get there.
- **Android**: made for Android 16. **It installs beside the Gume you have and doesn't bring its projects over**: finish or
  export them in the old one before you uninstall it. Both have the same name and icon for now.

**New in 0.13.2**
- The icon is now in shades of orange, on every system.
- Gume has a [site](https://gume-app.github.io/gume/) and [documentation](https://gume-app.github.io/gume/docs/en.html), in English
  and Portuguese.

**Fixed in 0.13.1**
- **Mac**: closing the window left Gume running with nothing to show, and opening it again brought nothing back. Closing
  now ends it, and ⌘Q works.
- Work not saved is kept at the moment you close, on every system, and offered at the next start.

**New in 0.13**
- **Cut pauses**: finds the silences in a talk and takes them out of every track at once, with music playing on.
- **Your own assistant can edit for you**: connect Claude, ChatGPT, VS Code or LM Studio from the menu, and ask for things
  like "cut the pauses, add captions and make it vertical". Off until you turn it on. You see each request, and can stop
  it or undo it whole. Two recipes for whole jobs come with it. This is new, and little tested with real assistants yet.
- **Remove background** without a green screen, now with a third of the work per picture.
- **Speed up only the picture**, while the sound keeps its pace.
- **Smoother** playback and faster exports: frames are prepared ahead.
- **Safer exports**: replacing a file only happens once the new one is whole. Before, an export that failed or was
  cancelled could destroy the file it was replacing.
- **Android**: background removal, and more room for vertical videos.

New projects are saved as `.gume`. OpenCut doesn't open them.

**Everything it does**
- **Projects**: save and open `.gume` projects (and older `.opencut` ones), recent projects, autosave with recovery, and relinking
  media that moved. Gume tells you when a new version is out.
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
- **Windows 10/11** (x64): run `Gume-…-setup.exe` (no administrator rights needed); or the portable
  `.zip`: unzip the whole folder and run `Gume.exe`
- **macOS 11+** (Apple silicon + Intel): open the `.dmg` and drag Gume onto Applications
- **Linux** (x86_64, glibc 2.35 or newer, Vulkan): unpack the `.tar.gz` and run `./install.sh`, or start
  `./gume-desktop` straight from the folder
- **Android 10+** (early preview; exporting is still being checked on some phones):
  `Gume-…-android.apk`. It installs beside Gume 0.13.2 or older, and beside the old OpenCut app, and doesn't bring
  their projects over, so keep those until they are finished. Before installing a later version you will have to uninstall
  this one, which deletes the projects in the app: the signing key still changes between versions.

These builds are not code-signed yet.
- macOS: right-click Gume.app → Open the first time, or run `xattr -cr /Applications/Gume.app`.
- Windows: in the SmartScreen prompt choose "More info" → "Run anyway".

The background removal models (MediaPipe selfie segmentation by Google, and MODNet) are under Apache 2.0:
see Licences in the project menu.

FFmpeg is included under the LGPL 2.1 (licence and build recipe in the app's FFmpeg folder). On Linux,
the first export downloads the OpenH264 Video Codec provided by Cisco Systems, Inc.
