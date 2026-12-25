# The Android app's bridge to the engine

Kotlin sends JSON commands to the Rust engine (`rust/src/session.rs`) and gets the whole timeline
back. Screens never build that JSON themselves: they call `Editor` (Editor.kt) and read its typed
state (Model.kt). This file says what both sides agreed on.

```
Compose screen -> Editor.kt -> Engine.command(json) -> session.rs -> crates/editor
      ^              |
      +-- editor.timeline / catalog / jobs / preview (Compose state, set on the main thread)
```

## Rules

- **Times** in commands (`at`, `from`, `to`, `start`, `end`) are timeline seconds. In the state,
  keyframe and beat times are seconds from the start of their clip: add `clip.start`.
- **Values of enums** are the engine's own names (`"TealOrange"`), as listed in the catalog.
  Labels, already translated, come from the catalog too.
- **Colors** are numbers, 0xRRGGBB. Positions and offsets are `[x, y]` in fractions of the frame.
- **Partial objects** merge over what is there: `{"look":{"zoom":2}}` changes only the zoom, also
  in nested objects. `null` takes an optional part away: `{"look":{"mask":null}}`.
- **Track ids**: 0 is the main track, anything else a lane's `id`.
- **`together: true`** applies a clip command to everything selected along with that clip.
- Every edit is **one undo step**, all or nothing. A command that fails or changes nothing leaves
  no step.
- **Drags are one step**: commands with the same `coalesce` key in a row make a single one. With
  `rebase: true` the command starts over from the state before the drag, so send the total since
  the finger went down, not the last bit. Kotlin does all this with `live = true`; call
  `endLive()` when the finger lifts, which sends `end_drag`.
- **What comes by itself doesn't end a drag**: captions, a measured loudness and files just read
  (commands without a `coalesce` key) go into the edit before the drag going on, as a step of their
  own. Any other edit ends it. A total sent for a drag that has ended does nothing.
- **Errors** come back as `{"error": text, "code": code}`; `Editor.message` shows them translated
  (`engine_error_<code>` in `res/values*/strings_engine.xml`). A job's `error` is `"code: text"`;
  `Editor.jobs` has it translated.

## Editor.kt

`val editor = Editor(context, scope)`; call `close()` when done. Everything here is called on the
main thread and returns at once, unless it is `suspend`.

```kotlin
// State, all Compose-observable
val timeline: Timeline          // Model.kt
val catalog: Catalog            // empty lists until loaded, a moment after start
val jobs: Jobs                  // export, captions, model download, beats, loudness
val preview: Bitmap?            // newest rendered frame
val boxes: FrameBoxes           // what is on that frame and where, for touch handles
var playhead: Double            // read it; move it with seek()
val playing: Boolean
val voiceOver: VoiceOver?       // seconds and level (0..1) while recording
var message: String?            // translated; set null to dismiss
val importing: Boolean
val importProgress: Float?          // copying picked files in, 0..1; null when it can't be told
val exported: Exported?         // how the last export ended: Saved(uri, format), NotSaved, Failed(why)
val publishing: Boolean         // the finished file is on its way to the gallery
var file: File?
val drag: Int                   // goes up when a live change ends; a gesture that sees it change is over
Editor.open: StateFlow<Int>     // editors open or still closing

// Sliders: pass live = true on every change, endLive() in onValueChangeFinished
fun endLive()

// Building partial objects
patch("zoom" to 1.5, "color" to patch("brightness" to 0.2))

// Playback
fun togglePlay(); fun play(); fun pause(); fun advance(seconds: Double)
fun seek(time: Double)          // nothing during a voice-over
var moving: Boolean             // set while a finger moves: smaller, quicker frames; live edits do it themselves

// History, clipboard, selection
fun undo(); fun redo()
fun copy(); fun paste(); fun duplicate(); fun delete()
fun selectClip(id: Long, mode: Select = Select.Only)       // Only, Toggle, Range
fun selectItem(kind: ItemKind, id: Long, mode: Select = Select.Only)   // ItemKind.Caption / Text
fun selectAll(); fun selectNone()

// Files
fun import(uri: Uri, target: String)                       // "main" (end), "insert" (at the playhead), "overlay", "audio", "library"
fun import(uris: List<Uri>, target: String)                // one undo step; photos included
val added: List<Long>                                      // the clips the last import or addMedia brought
fun cancelImport()                                         // nothing of what was being copied stays
fun addMedia(media: Long, place: Place); fun addMedia(media: Long, target: String)   // targets as above; "audio": only the sound
fun replaceMedia(clip: Long, media: Long); fun replaceMedia(clip: Long, uri: Uri)
fun relink(media: Long, uri: Uri)                          // Media.missing
fun renameMedia(media: Long, name: String); fun removeMedia(media: Long); fun removeUnusedMedia()
fun save(): Boolean; fun open(project: File)               // false: could not be written. It also saves by itself every 30 s, and a new project 2 s after something enters it
fun importSrt(uri: Uri); suspend fun exportSrt(uri: Uri): Boolean

// Clips
fun split(); fun splitAll()                                // at the playhead
fun trim(id: Long, edge: Edge, delta: Double, live: Boolean = false)   // live: total since the drag began
fun trimToPlayhead(edge: Edge)
fun moveClipTo(id: Long, place: Place, start: Double)      // Place.Main, At(index), End, Lane(id), NewLane(index)
fun liftToOverlay(id: Long)
fun moveSelection(delta: Double, live: Boolean = false)    // lane clips, texts, captions; live: total
fun dropSelectionAt(id: Long, index: Int)   // At: main-track clips
fun setSpeed(id: Long, speed: Double, together: Boolean = false, live: Boolean = false)
fun setNormalSpeed(id: Long, together: Boolean = false)   // and the sound back in step
fun setPictureSpeed(id: Long, on: Boolean, together: Boolean = false)   // the speed is only the picture's
fun setFades(id: Long, fadeIn: Double, fadeOut: Double, live: Boolean = false)
fun setFit(id: Long, fill: Boolean, together: Boolean = false)
fun setFit(ids: Collection<Long>, fill: Boolean, behind: Background? = null)   // main-track clips, one step
fun setReversed(id: Long, on: Boolean, together: Boolean = false)
fun freeze(duration: Double = 2.0)                         // at the playhead, main track
fun detachAudio(id: Long)

// Picture. Reads and writes at the playhead: with keyframes, a change makes one there
fun setLook(id: Long, look: JSONObject, together: Boolean = false, live: Boolean = false)
fun colorsToAll(id: Long)
fun setEffects(id: Long, effects: List<Effect>, live: Boolean = false)
fun setAnimations(id: Long, animations: JSONObject, live: Boolean = false)   // patch("enter" to patch("kind" to "Fade", "duration" to 0.5)), or "enter" to null
fun setBackground(id: Long, background: Background, live: Boolean = false); fun backgroundToAll(id: Long)

// Keyframes. No property: add pins zoom, offset, rotation, opacity; the others mean every property
fun toggleKeyframe(id: Long, property: String)             // the diamond, at the playhead
fun addKeyframe(id: Long, property: String? = null, at: Double = playhead)
fun removeKeyframe(id: Long, property: String? = null, at: Double = playhead)
fun moveKeyframe(id: Long, from: Double, to: Double, property: String? = null, live: Boolean = false)
fun clearKeyframes(id: Long, property: String? = null)
fun setEasing(id: Long, easing: String, at: Double = playhead, property: String? = null)

// Transitions: `clip` is the one before the cut
fun setTransition(clip: Long, kind: String?, duration: Double? = null, live: Boolean = false)
fun transitionToAll(kind: String?, duration: Double? = null)
fun setAspect(value: String)

// Sound
fun setVolume(id: Long, volume: Double, together: Boolean = false, live: Boolean = false)   // at the playhead, 0..2
fun setMuted(ids: Collection<Long>, on: Boolean)                        // whole clips; volume keyframes go, and off brings back the level before
fun setSound(id: Long, sound: JSONObject, together: Boolean = false, live: Boolean = false) // pan, denoise, equalizer, voice
fun setNormalized(id: Long, on: Boolean, together: Boolean = false)     // measures in the background: Clip.measuring
fun toggleBeats(id: Long)                                               // for its whole file, found in the background: Clip.beatsShown, findingBeats, beats
fun startVoiceOver(muted: Boolean = false): Boolean; fun stopVoiceOver(); fun cancelVoiceOver()   // the screen asks for RECORD_AUDIO first

// Tracks (0 = main)
fun setTrackHidden(track: Long, on: Boolean); fun setTrackMuted(..); fun setTrackLocked(..); fun setDuck(..)
fun renameTrack(track: Long, name: String)
fun setTrackVolume(track: Long, volume: Double, live: Boolean = false); fun setMasterVolume(volume: Double, live: Boolean = false)
fun moveTrack(track: Long, index: Int)                     // among its kind, 0 at the bottom
fun closeGaps(track: Long)

// Texts, shapes, captions. Styling goes to all selected ones
fun addText(text: String, look: String? = null, live: Boolean = false); fun addShape(kind: String); fun addCaption(text: String)   // at the playhead
fun setText(kind: ItemKind, id: Long, text: String, live: Boolean = false)
fun setStyle(style: JSONObject, live: Boolean = false)     // any field of CaptionStyle, "animation" to patch("enter" to "Fade")
fun setShape(shape: JSONObject, live: Boolean = false)     // any field of Shape
fun applyTextLook(look: String); fun applyTemplate(template: String)    // template: selected captions, or all when none is
fun placeItem(kind: ItemKind, id: Long, x: Double, y: Double, live: Boolean = false)   // captions: only those with an anchor
fun trimItem(kind: ItemKind, id: Long, edge: Edge, delta: Double, live: Boolean = false)     // live: total
fun setItemSpan(kind: ItemKind, id: Long, start: Double, end: Double)
fun splitItem(kind: ItemKind, id: Long)                    // at the playhead
fun mergeSelected(); fun mergeNext(kind: ItemKind, id: Long)
suspend fun find(text: String, matchCase: Boolean = false): List<Pair<ItemKind, Long>>
fun replaceText(find: String, with: String, matchCase: Boolean = false): Int

// Pictures for the timeline: null or empty until read, then the reader recomposes or redraws
fun thumbnail(media: Long): Bitmap?
fun filmstrip(media: Long, time: Double): Bitmap?          // nearest picture to `time`, seconds into the file
fun waveform(media: Long): FloatArray                      // 50 peaks a second, 0..1
suspend fun samples(list, values, from: Long, to: Long? = null, found: (String, Bitmap) -> Unit)
    // cards of "filters", "effects" or "transitions" on the thumbnail of media `from` (`Engine.sample`, rust/src/samples.rs)
suspend fun textPicture(request: String): Bitmap?          // for menus: {"text": "Hi", "look": "Neon"}, or "template", "style"

// Export, captions
fun startExport(options: ExportOptions); suspend fun estimate(options: ExportOptions): Estimate?
fun publish()                                              // again, when `exported` is NotSaved: the first time it goes to the gallery by itself
fun forgetExport()
fun startCaptions(options: CaptionOptions); fun downloadModel(quality: String)
fun cancel(job: String); fun clear(job: String)            // "export", "captions", "model"; the last two clear themselves and say how it went
```

`clip.lookAt(playhead)` and `clip.volumeAt(playhead)` give what is shown at a moment with
keyframes; `clip.soundStart`, `soundEnd`, `soundSource(into)` and `soundIsOver` say what is heard when, also when only
the picture is sped up; `clip.hasKeyframe(property, playhead)` fills the diamond. For several texts,
`timeline.sharedStyle { it.fontSize }` is the common value, or null when they differ.

## State

`{"op":"state"}`, and the answer to every edit. Left out: whatever is at its default, in `look`,
`sound`, `style`, `animations`, `keyframes`. `duration` is where the last clip, caption or text ends.

```jsonc
{
  "revision": 12, "edits": 7, "duration": 8.0, "size": [1920, 1080], "frame_rate": 30, "aspect": "Original",
  "covered": null,                               // tall frames (2:3 or taller): {"top": 0.11, "bottom": 0.22, "side": [left, top, bottom]}, what the apps lay over it
  "master_volume": 1, "can_undo": true, "can_redo": false, "can_paste": false, "dirty": true, "file": null,
  "selected": 5, "selection": [3, 5],            // clips; the last one is the one controls act on
  "main_track": {"id": 0, "name": "", "hidden": false, "muted": false, "locked": false, "volume": 1},
  "main": [{
    "id": 5, "media": 1, "name": "a.mp4", "start": 0, "duration": 4, "source_start": 0,
    "speed": 1, "volume": 1, "fade_in": 0, "fade_out": 0,
    "has_video": true, "has_audio": true,
    "held": false,                               // a photo or freeze frame: speed and reverse mean nothing
    "frozen": false, "reversed": false, "can_detach_audio": true,
    "can_speed_picture_only": true,              // it has a moving picture and a sound
    "picture_speed": null,                       // or {"heard": {"offset": 0, "duration": 3, "source_start": 0}, "in_step": true}: the speed is only the picture's.
                                                 // The sound plays at 1x and forwards, `offset` seconds into the clip; fades are at its ends. "heard": null is all silent; `in_step`: it goes with the picture
    "look": {}, "effects": [{"kind": "Blur", "intensity": 0.5}],
    "animations": {"enter": {"kind": "Fade", "duration": 0.5}},
    "keyframes": {"zoom": [{"time": 1, "value": 2, "easing": "Linear"}]}, "keyframe_times": [1],
    "sound": {}, "measuring": false, "beats": [0.5, 1.0], "finding_beats": false,
    "beats_shown": true,                         // for its file, even if none falls in this clip
    "fill": false, "background": "Black",        // or {"Color": 16777215}, {"Blur": 0.5}; main track only
    "transition": {"kind": "Dissolve", "duration": 0.6}   // into the next clip; main track only
  }],
  "lanes": [{"id": 9, "kind": "overlay", "name": "", "hidden": false, "muted": false, "locked": false,
             "duck": false, "volume": 1,
             "clips": [{ /* as above, plus */ "scale": 1, "position": [0.5, 0.5]}]}],   // bottom first; kind "overlay" or "audio"
  "captions": [{"id": 0, "start": 0, "end": 2, "text": "Hi", "title": "Hi", "selected": false,
                "style": {}, "anchor": null, "shape": null, "color": 16777215, "bold": false, "size": 32}],
  "texts": [],                                   // same; "anchor" is the center, "shape" for shapes. Captions have an anchor when made in a tall frame
  "media": [{"id": 1, "name": "a.mp4", "path": "/…", "duration": 4, "width": 1920, "height": 1080,
             "has_video": true, "has_audio": true, "still": false, "missing": false, "used": true}],
  "result": {}                                   // of this command, when it has one: see below
}
```

## Commands

Fields in brackets are optional. `clip` stands for `"id"` and, where marked *, `["together"]`.
Any edit takes `["coalesce"]` and `["rebase"]`.

| op | fields | does |
|---|---|---|
| `import` | `path` or `paths`, `target`, `at` | `result: {media: [ids], clips: [ids], failed}`; `failed` counts files that can't be read, an error only when none can |
| `add_media` | `media`, `target` or `place`, `at` | a library item onto the timeline |
| `rename_media` `remove_media` | `media`, `name` | |
| `remove_unused_media` | | `result: {count}` |
| `relink` | `media`, `path` | |
| `replace_media` | `id`, `media` or `path` | |
| `select` | `kind` (`clip` `caption` `text` `none`), `id`, `[mode]` (`only` `toggle` `range`) | |
| `select_all` | | with only some captions (or texts) selected: all of those first |
| `split` `split_all` | `at` | what is selected there, or the main clip; everything |
| `trim` | `id`, `edge` (`start` `end`), `delta` | |
| `trim_to` | `edge`, `at` | the selection, or the main clip there; `result: {playhead}` |
| `move_clip` `move_lane_clip` | `id`, `start` | |
| `move_to` | `id`, `place`, `start` | `place`: `"main"`, `"end"`, `{"at": index}` (among the other main clips), `{"lane": id}`, `{"new_lane": index in lanes}` |
| `move_selection` | `delta` | `result: {moved}` |
| `drop_selection` | `id`, `start` or `index` | `index`: among the main clips that stay |
| `delete` `copy` `cut` `duplicate` | | |
| `paste` | `at` | |
| `speed` * | `id`, `value`, `["rejoin"]` | `rejoin`: at normal speed, forwards, also turns `picture_speed` off |
| `picture_speed` * | `id`, `on` | the speed is only the picture's, the sound keeps its pace; clips without both are left alone |
| `volume` * | `id`, `value` | one level for the whole clip; drops its volume keyframes |
| `set_volume_at` * | `id`, `volume`, `at` | |
| `fades` | `id`, `in`, `out` | |
| `fit` * | `id` or `ids`, `fill`, `[background]` | `ids`: main-track clips |
| `reverse` * | `id`, `on` | |
| `freeze` | `at`, `[duration]` | `result: {clip}` |
| `detach_audio` | `id` | `result: {clip}`, the new sound clip |
| `set_overlay` | `id`, `[scale]`, `[position]` | |
| `set_look` * | `id`, `look`, `[at]` | with `at`, keyframed properties get a keyframe there. `look.cutout` removes the background: see below |
| `colors_to_all` `background_to_all` | `id` | |
| `set_effects` | `id`, `effects` | the whole list |
| `set_animations` | `id`, `animations` | |
| `set_background` | `id`, `background` | |
| `add_keyframe` `remove_keyframe` `clear_keyframes` | `id`, `[property]`, `at` | |
| `move_keyframe` | `id`, `[property]`, `from`, `to` | |
| `set_easing` | `id`, `[property]`, `at`, `easing` | |
| `transition` | `id`, `kind` (`none` to remove), `[duration]` | |
| `transition_to_all` | `kind`, `[duration]` | |
| `aspect` | `value` | |
| `set_track` | `track`, `[hidden]` `[muted]` `[locked]` `[duck]` `[name]` `[volume]` | |
| `move_track` | `track`, `index` | |
| `close_gaps` | `track` | |
| `master_volume` | `volume` | |
| `set_sound` * | `id`, `sound` | `normalize: false` also forgets a measurement going on |
| `normalize` * | `id`, `on` | turning on is a job |
| `beats` | `id`, `on` | a job the first time; not an edit |
| `voice_over` | `path`, `at`, `lead` | `lead`: seconds recorded before the timeline played |
| `add_text` | `at`, `[text]`, `[look]`, `[style]`, `[duration]`, `[position]` | `result: {id}` |
| `add_shape` | `at`, `kind`, `[shape]`, `[duration]`, `[position]` | `result: {id}` |
| `add_caption` | `at`, `text` | `result: {id}` |
| `set_text` | `kind` (`caption` `text`), `id`, `text` | |
| `set_style` | `style`, `[kind, id]` | the selected ones, or that one |
| `set_shape` | `shape`, `[id]` | |
| `apply_text_look` | `look` | keeps size, place and animation |
| `apply_template` | `template` | |
| `move_text` | `[kind]`, `id`, `x`, `y` | |
| `trim_item` | `kind`, `id`, `edge`, `delta` | |
| `set_item_span` | `kind`, `id`, `start`, `end` | |
| `split_item` | `kind`, `id`, `at` | `result: {id}` |
| `merge_selected`, `merge_next` | `kind`, `id` | |
| `replace_text` | `find`, `with`, `[match_case]` | `result: {count}` |
| `import_srt` | `path` | replaces the captions |
| `undo` `redo` | | |
| `end_drag` | | the finger is up; answers `{}` |
| `new`, `open` `save` | `path` | |

These answer with something else than the state, and change nothing:

| op | fields | answer |
|---|---|---|
| `catalog` | | every choice there is, and `limits` |
| `boxes` | `at` | `{"clips":[box], "texts":[box], "captions":[box]}`, lowest first; a box is `{id, x, y, width, height, rotation}`, center and size in fractions of the frame, as things rest: animations don't move it |
| `find` | `text`, `[match_case]` | `{"found": [{"kind", "id"}]}` |
| `estimate` | export options | `{"bytes", "width", "height", "frame_rate", "needs_fine_model"}`; the last one: this export fails until the fine model is downloaded |
| `export_srt` | `path` | `{}` |
| `jobs` | | see below; also brings finished results in |

### Texts and captions in the frame

`session/framing.rs`. Existing items never move by themselves, and the engine's own defaults are untouched.

- New texts and captions, and new words or looks for them, get smaller letters when their longest word would leave the frame. While
  the same item is being written they grow back once the word is gone. What was enlarged or turned by hand is left alone.
- In a tall frame new captions get an anchor, clear of `covered`; those shown at the same time go one above the other, and more lines
  grow away from the edge. `position` in their style puts them at that edge again. New texts end above the covered bottom.
- New texts and captions in the middle of a tall frame get a `wrap_width` that keeps their words off the column of buttons, and long
  words get smaller for the same. Those put higher up have all the width.

### Jobs

`export` (`path` + options), `captions` (`quality`, `language`, `source`: `all`, `main`, or a
clip or track id), `download_model` (`quality`, for captions), `download_cutout_model`
(`[quality]`, `Fine` if left out), `normalize` and `beats` start a thread and return at once.
`cancel` and `clear` take `job`: `export`, `captions`, `model`, `cutout_model`. `{"op":"jobs"}`:

```jsonc
{
  "export": {"progress": 0.4, "done": false, "error": null, "path": "/…"},   // null when there is none
  "captions": {"stage": "listening", "progress": 0.4, "done": false, "error": null, "count": 0},  // starting downloading reading listening
  "model": {"quality": "Fast", "progress": 0.4, "done": false, "error": null},
  "cutout_model": {"quality": "Fine", "progress": 0.4, "done": false, "error": null},
  "busy": true,                 // something is still running, loudness and beats included
  "notes": [{"code": "beats_found", "count": 12}],   // each told once
  "revision": 13                // newer than your state's: ask for the state
}
```

Export options, all optional: `format`, `resolution`, `frame_rate` (null: as the video), `quality`,
`video_bit_rate` (null: from the quality), `audio_bit_rate`, `gif_size`, `gif_frame_rate`,
`range` (`[start, end]`, null: everything; a `Png` is the frame at the start).

### Removing the background

People stay, the rest becomes see-through: an overlay shows the tracks below, a main-track clip its
`background`. For any clip with a picture, photos too. The engine does it; **`Editor.kt`, `Model.kt`
and the panel are still to be written**.

```jsonc
{"op": "set_look", "id": 5, "look": {"cutout": {}}}                    // on: Fast, edge 0, softness 0.3
{"op": "set_look", "id": 5, "look": {"cutout": {"quality": "Fine"}}}   // any of the three fields; turns it on too
{"op": "set_look", "id": 5, "look": {"cutout": {"edge": -0.4}}, "coalesce": "drag 7"}   // a slider
{"op": "set_look", "id": 5, "look": {"cutout": null}}                  // off
```

In the state `look.cutout` is there only when it is on, and then whole:
`{"quality": "Fast", "edge": 0.0, "softness": 0.30000001192092896}`. `edge` goes from -1 (tighter)
to 1 (looser), `softness` from 0 (crisp) to 1. It has no keyframes, and "colors to all" leaves it out.

The catalog has `cutout_qualities` (as `caption_qualities`: `value`, `label`, `megabytes`,
`downloaded`; `Fast` is part of the app, with 0 megabytes) and `limits.cutout_edge`,
`limits.cutout_softness`. Ask for it again once a download ends: `downloaded` changes.

What the panel needs:

- A switch, the two qualities, and sliders for edge and softness, all through `setLook`
  (`live = true` while dragging, then `endLive()`). Not for clips without a picture.
- A line saying that **the preview always uses Fast**: with `Fine` only the exported video is finer,
  and it takes many times longer to export.
- For `Fine` while not `downloaded`: its size, a download button (`download_cutout_model`), progress
  and cancel. It can be chosen before it is downloaded: only the export needs it.

Before an export, `estimate` with the same options. If `needs_fine_model`, offer the download instead
of starting; it looks only at clips seen in the chosen range, and is false for sound-only formats.
An export started anyway ends with the error `fine_model_missing: ...` and writes nothing: it never
falls back to Fast by itself.

A download ends with `error` null, or `cancelled` (say nothing), `download` (no connection, or a
damaged file: nothing is kept, try again) or `cannot_save` (the phone is full). While one runs another
is `busy`. To stop it send `cancel`, and `clear` once it is `done`. Opening another project stops it too.

In Kotlin:

- `Editor.explain` needs `"fine_model_missing" -> R.string.engine_error_fine_model_missing`; the text
  is in both languages already. Until then the app shows the engine's English.
- `Look` needs `cutout`, `Catalog` the qualities and limits, `Estimate` `needsFineModel`, `Jobs`
  `cutoutModel`.
- `Editor.clear` takes any other job for `model`: `cutout_model` needs a branch of its own, and
  reloads the catalog like `model`. `acceptJobs` has to finish it, and `close` to cancel it.

## Where things are

- `rust/src/session.rs`: `Bridge` (what a handle points at) and running a command as one undo step;
  `rust/src/session/`: the commands by subject, the state, the catalog, the jobs and the tests.
- `Engine.kt`: the native functions. `Editor.kt` is their only user but for `Pictures.kt`
  (thumbnails, filmstrips, waveforms) and `Playback.kt` (sound out, microphone in), both behind it.
  `MediaFiles.kt` copies picked files in and exports out.
- `res/values*/strings_engine.xml`: errors, and the catalog's labels as `list.value=label`. A new
  choice in the engine needs one in both files, or a Rust test fails.

The first screens' `style` (`change`, `value`), `duck` (`id`, `on`), `add_media` with `target`, and
transition names like `fade_white` still work.
