# The Android app's screens

How the Compose side is laid out. What the panels may ask of the engine is in [PROTOCOL.md](PROTOCOL.md).

| File (`app/src/main/java/app/opencut/android/`) | Holds |
|---|---|
| `MainActivity.kt` | the theme, and home or the editor |
| `HomeScreen.kt`, `Projects.kt` | the start screen; project files, their pictures and lengths |
| `EditorScreen.kt` | top bar, transport, toolbar, panel host, Back, autosave |
| `EditorUi.kt` | `Panel`, `EditorUi` (what is open, the export settings), `LocalEditorUi` |
| `EditorLayout.kt` | how the height is shared between the preview, the timeline and the panel |
| `PreviewArea.kt`, `TimelineView.kt` | the two big areas |
| `FullScreen.kt` | the video alone, the way up that suits it, with controls that fade |
| `preview/` | what fingers do to the picture (`PreviewHands`), boxes that may be turned |
| `timeline/` | where things are (`Rows`), gestures (`Hands`, `Drags`), drawing (`Paint`), track heads and their menu (`Heads`), `ScrubBar`, the timeline as one line, and `TimelineState`: zoom, scroll, snapping, choosing several |
| `panels/*.kt` | what opens in place of the toolbar |
| `ui/*.kt` | theme and components |

## Filling in a panel

Every panel is `@Composable fun XPanel(editor: Editor, onClose: () -> Unit)` in package
`app.opencut.android.panels`, already wired to the shell:

- `MediaPanel.kt`: `ImportPanel` `LibraryPanel` `ReplacePanel`, and `LocalPickers`: every file picker of the app, registered once by `EditorScreen` so that an answer is never lost when the system restarts the app under the picker
- `TextPanels.kt`: `TextEditPanel` `TextStylePanel` `TextAnimationPanel` `TextTemplatesPanel`; `ShapePanels.kt`: `ShapesPanel`; `CaptionPanels.kt`: `CaptionsListPanel`; `AutoCaptionsPanel.kt`: `AutoCaptionsPanel`; what they share is in `TextPieces.kt`
- `LookPanels.kt`: `FiltersPanel` `AdjustPanel` `EffectsPanel` `TransformPanel` `MaskPanel` `ChromaKeyPanel` `BlendPanel` `BackgroundPanel` `AnimationsPanel` `KeyframesPanel` `TransitionsPanel` `SpeedPanel`, and `KeyframeButton(editor)` for the transport row
- `CutoutPanel.kt`: `CutoutPanel` ("Remove background"), and `FineMissing` for the export panel. "Green screen" is `ChromaKeyPanel`, another tool
- `SoundPanels.kt`: `VolumePanel` `SoundToolsPanel` `VoiceOverPanel` `BeatsPanel` `MusicPanel`
- `ExportPanel.kt`: `ExportPanel`; `FormatPanels.kt`: `FormatPanel`, and `FitPanel` for clips of another shape than the frame

1. Write the panel inside `PanelFrame`.
2. Add it to the `…PanelsReady` set at the top of its file. **Until then the toolbar has no button
   for it**, so an unfinished panel never reaches anybody.
3. Put its texts in `strings_<area>.xml` (`text`, `look`, `sound`, `export`, `media`), in both
   `values/` and `values-pt/`, names starting with `<area>_`.

A panel fills the space it is given (36 to 44% of the height; `FitPanel` alone is as high as its content) and never opens a modal sheet, so the
preview stays in sight. The shell closes a panel whose `Need` (a clip, or a text or caption) is no
longer selected; still, read the selection with `?: return`, since it may go a frame earlier.
Selecting another clip keeps the panel open: `remember(clip.id)` whatever belongs to the clip.

`LocalEditorUi.current` gives the `EditorUi`: `open(Panel.X)`, `open(Panel.X, back = Panel.Y)` (its check mark and Back then lead to Y), `openImport(ImportTarget)`,
`openTransitions(clipBefore)`, `closePanel()`; `cut` is the clip before the cut being edited,
`importTarget` where imports go, `export` the export settings the top bar sums up.

`PreviewArea(editor, modifier, alone)` and `TimelineView(editor, compact, onAdd, onCut)` fill what `SplitLayout` gives them;
`LocalEditorUi.current.timeline` is the timeline's state. `split()` in `EditorLayout.kt` decides, from the shape of the frame:

- A **tall** frame gets what the timeline can do without: the timeline is as high as its ruler and rows, up to about a third, and
  scrolls beyond that. A **wide** one gets the height its width asks for, and the timeline the rest.
- With a panel open the timeline stays, compact, if the whole frame fits above it. If not, a `ScrubBar` takes its place, except for
  panels about moments (`Panel.timed`: keyframes, beats, transitions, voice-over, music) on screens of 620dp or more.
- With the keyboard up the panel shrinks to what is being typed (on a screen under 700dp to one line, and a tall frame takes the top bar's place too), and the transport and scrub bar show only where they take nothing from the frame.
- Heights move smoothly, and never while a finger is down (`ui.touched`, `stillWhile`).

## Tall and wide videos

- `timeline.ratio` is the frame's; `timeline.misfits` are the main clips of another shape. `FitPanel` opens by itself, once, for
  misfits just added, and is the first tool of such a clip. It changes nothing until something is picked, and then only the clips
  it was opened for (`ui.fitting`) unless "All" is.
- `timeline.covered` (tall frames only) is what TikTok, Reels and Shorts lay over the picture. The preview draws it with
  `ui.showsCovered` (the button beside full screen), or while a text or caption is dragged over it. It is a guide, never part of the video.
- The handles of something small are a little outside it, so that they don't hide a short word (`PreviewHands.handles`, for drawing
  and touching alike). With the keyboard up there are none.
- Full screen turns the phone for a wide frame only. The app is portrait otherwise: `MainActivity` says so again when it starts, since
  the system remembers the last orientation asked for.

During a voice-over the timeline and the preview take no touches.

## Removing the background

- Fast works at once and is what the preview always shows. Fine needs a download, that always asks first; it goes on with the panel
  closed (`jobs.cutoutModel`, shown over the preview) and says how it ended.
- While `estimate.needsFineModel`, `FineMissing` takes the place of the export button: download, or export with Fast, which changes
  the clips (`editor.useFastCutout`, one undo step). Nothing falls back to Fast by itself.
- For main-track clips the panel offers what to put behind: a colour or blur (`Panel.Background`, which leads back here), or a
  video or photo. Only once one is picked, `editor.putBehind` puts it in the clip's place, filling the frame, as long as the clip
  (a shorter video starts over), and lifts the clip over it. Later clips stay where they are, and it is one undo step.
- `Timeline.fineClips` follows the engine's `cuts_out_finely`, transitions included: change both.

## Speeding up only the picture

A switch in `SpeedPanel`, for clips with both a picture and a sound (`Clip.canSpeedPictureOnly`). The engine works out what is then
heard and when (`Clip.ownSound`). The waveform and the fades on the timeline go by `soundStart`, `soundEnd` and `soundSource`, never by
`sourceTime`, which is the picture's. Where the clip is silent there is no waveform.

## Files the app keeps

Projects are saved when the app is left or closed, every 30 seconds while editing (a new one within 2 seconds of having something in it), and before an
export or captions. The home screen deletes copied media, voice-overs and unpublished exports that
no saved project uses (`forgetUnusedFiles`), once no editor is open.

## Components (`app.opencut.android.ui`)

```kotlin
PanelFrame(title, onClose, modifier, tabs: List<String>, tab: Int, onTab, onReset: (() -> Unit)?, scroll = true) { … }
ValueSlider(label, value: Float, onChange, modifier, range, default: Float?, format, enabled, track: Brush?, onFinished)
ChipRow(options: List<Pair<String, T>>, selected: T?, onSelect, modifier)
SegmentedTabs(labels, selected: Int, onSelect, modifier)
PickGrid(items, selected: T?, onPick, label: @Composable (T) -> String, modifier, cellWidth, pictureRatio, isOn) { item -> … }   // needs scroll = false; isOn lights several
SwatchRow(color: Long?, onPick, modifier, swatches)
ColorPicker(color: Long, onChange, modifier, swatches, onFinished)
SwitchRow(label, checked, onChange, modifier, hint, enabled)
ToolButton(icon, label, onClick, modifier, enabled, active, tint); ToolStrip(modifier, scroll) { … }
IconAction(icon, description, onClick, modifier, enabled, tint, iconSize)
PrimaryButton / SecondaryButton(label, onClick, modifier, enabled, icon)
SectionLabel(text); Hint(text); FitText(text, color, style, modifier)   // one line, smaller rather than cut
EmptyState(icon, title, modifier, hint, action)
ConfirmDialog(title, text, confirm, onConfirm, onDismiss, destructive, other: Pair<String, () -> Unit>?)   // other: in place of Cancel
TextDialog(title, value, confirm, onConfirm, onDismiss, blank: String?)   // blank: what no text means; null refuses it
ProgressDialog(title, progress: Float?, onCancel: (() -> Unit)?, detail)
MessageBar(message, onDismiss, modifier)      // the shell shows editor.message with it
rememberTick(): () -> Unit                    // haptic tick, for snaps
FrameShape(ratio, side, color)                // the outline of a frame
ratioName(Float): String                      // "9:16", or "9:19.5" for what has no name
percent(Float): String; rgb(Long): Color; hex(Long): String
```

- `ValueSlider`: `onChange` is every move, `onFinished` once at the end: with `Editor`, pass
  `live = true` in the first and call `endLive()` in the second. It catches on `default` and a
  double tap goes back to it. It moves by as much as the finger does, so a touch never jumps.
- Colours are `Long` 0xRRGGBB like the engine's. Draw with `Palette` (track colours too), `Space`,
  `Radius` and `MaterialTheme.typography` (Inter; `labelSmall`, 11sp, is the smallest there is).
- The app is always dark. `Palette` follows `dark()` in `apps/desktop/src/theme.rs`: change both.

## Icons

`painterResource(R.drawable.ic_<name>)`, the Lucide name with underscores. Missing one? Add it to
`NAMES` in `tools/icons.py` and run `python3 apps/android/tools/icons.py`. There are no Material icons.
Licences of Lucide, Inter and the model that finds people (MediaPipe selfie segmentation, Apache 2.0) ship in `assets/licenses/`.
