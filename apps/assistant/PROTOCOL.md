# What the helper and the editor say to each other

An assistant starts `gume-assistant` and talks MCP to it over stdin and
stdout. The helper passes each tool call to the open editor over a socket file.
This page is the contract for that socket. The assistant never sees it.

The helper may be older than the editor: Claude Desktop keeps its own copy. So
tools and fields are added, never renamed or removed, and nothing optional
becomes required.

## The socket

- `.gume/assistant.sock` in the person's home folder, as
  `std::env::home_dir()` gives it, on every system. No other place, no setting.
- Linux and macOS: the folder is 0700 and the socket 0600.
- The editor makes both when the person turns the switch on, and removes the
  socket when it is turned off or the editor closes.
- One connection per call. The helper sends one line and reads one line, then
  closes. Lines are UTF-8 JSON, end in `\n`, and are at most 1 MB
  (1,048,576 bytes) with it.

The helper has at most five connections open: one for ordinary calls, which it
sends one at a time in the order they came, up to three `check_job` and one
`cancel_job`, which don't wait in that line. Several helpers may run at once.
An editor with too many connections answers `busy` and closes.

## The call

```json
{"v":1,"helper":"0.8.0","client":"Claude","tool":"cut_pauses","args":{"request":"Cut the pauses"},"wait_ms":49900}
```

| Field | |
|---|---|
| `v` | Number of this contract. It changes only if this page can't be kept |
| `helper` | The helper's version, for the log |
| `client` | What the assistant calls itself, at most 64 characters. Unverified: quote it. Empty if it didn't say |
| `tool` | One of the 13 names |
| `args` | Always an object. Fields left out or `null` are absent |
| `wait_ms` | How long the helper waits from now, at most 50,000 |

The helper has already checked `args` against `src/tools.json`. The editor
checks everything again, since any program of the same person can connect:
unknown fields are refused, numbers and lengths limited.

**The time limit.** The editor answers within `wait_ms`. A call that hasn't
started by then is dropped and never runs. If the person still hasn't answered
the permission question, answer `needs_person` before it ends. The helper gives
up 3 s after it.

**The helper leaves.** It closes the connection when the assistant cancels. A
call that hasn't started should then be dropped. One that has started finishes;
undo takes it back.

## The answer

```json
{"v":1,"ok":{"changed":"Cut 14 pauses, 38.2 s shorter","duration":92.4,"revision":8,"warnings":[]}}
{"v":1,"error":{"code":"locked_track","message":"Track \"Voice\" is locked. Ask the person to unlock it."}}
```

`ok` is any JSON value and reaches the assistant as it is, as text. `error`
reaches it as `code: message`, marked as a failure. The message says what to do
next, in plain English.

**Versions.** An editor that still understands the helper's `v` answers with
that same number. One that doesn't answers with its own number and the error
`other_version`. From an answer with another number the helper reads nothing
but `v`: if it is higher the person must connect the assistant again from Gume;
if lower they must update Gume.

An older editor that gets a tool it doesn't know answers `unknown_tool`.

## Values

- Times are seconds in the video as it is now, as numbers.
- Pages count from 1.
- Clip, title and caption ids and `revision` are whole numbers. Track ids are
  text: `"main"` or the number of the track, like `"3"`. Job ids are text.
- `music_tracks` takes only tracks whose `kind` is `sound`.
- Colors are `"#RRGGBB"`.
- `request` is at most 80 characters. Join runs of white space into one space
  and trim before comparing.
- Names of looks, templates and languages are those `get_project` lists,
  compared without regard to capitals. Languages may also be codes, like `pt`.
- Answers never have folders. Text from the project has no control or
  direction marks, is limited in length, and sits in fields of its own.
- Keep an answer under 40,000 characters: assistants cut off long ones. Split
  it in pages.

## The tools

`?` marks what may be left out. Limits are in `src/tools.json`, which is what
assistants see.

| Tool | `args` |
|---|---|
| `get_project` | `from?` `to?` `page?` |
| `get_captions` | `from?` `to?` `words?` `page?` |
| `cut_pauses` | `request` `shortest?` (0.7) `keep?` (0.15) `music_tracks?` `preview?` (false) |
| `remove_ranges` | `request` `revision` `ranges: [{from, to}]` `music_tracks?` |
| `make_captions` | `request` `language?` `source?` (`all`, `main` or a track id) `color?` `template?` `position?` |
| `style_captions` | `request` `ids?` (all captions) `color?` `highlight_color?` `template?` `size?` `bold?` `uppercase?` `background?` `position?` |
| `fix_captions` | `request` `changes: [{id, text}]` |
| `add_title` | `request` `revision` `text` `at` `duration?` (3) `look?` `position?` (`middle`) |
| `set_format` | `request` `format` `fill` |
| `undo_request` | `request` |
| `export_video` | `name?` `resolution?` (`1080p`) `quality?` (`recommended`) |
| `check_job` | `job` |
| `cancel_job` | `job` |

`position` is `top`, `middle` or `bottom`. When `template` comes with other
fields, it is applied first.

What the editor answers:

| Tool | `ok` |
|---|---|
| `get_project` | `name` `revision` `duration` `format` `width` `height` `tracks: [{id, name, kind, music, locked, silent, clips: [{id, name, start, end}]}]` (`kind` is `main`, `overlay` or `sound`) `titles: [{id, text, start, end}]` `captions` (how many) `looks` `templates` `languages` `jobs: [{job, state, percent}]` `page` `pages` |
| `get_captions` | `revision` `captions: [{id, start, end, text, shortened?, words?: [{text, start, end}], words_guessed?}]` `page` `pages` |
| `cut_pauses` with `preview` | `pauses: [{from, to}]` (what would go, ready for `remove_ranges`) `count` `seconds` `revision` `warnings?` |
| Edits | `changed` (a sentence) `duration` `revision` `warnings` (sentences) |
| `make_captions`, `export_video` | `job`, and `file` (a name only) for an export |
| `check_job` | `job` `state` `percent?` `result?` `error?: {code, message}` |
| `cancel_job` | `job` `state` |

The helper itself reads only `state` of `check_job`. It is `running` until the
job is over, then `done`, `failed` or `cancelled`. **The helper does the
waiting:** the assistant's `wait` never reaches the editor. The editor answers
at once, and the helper asks again, every second at most, until `state` isn't
`running` or the time is up.

## Errors

From the editor:

| Code | When |
|---|---|
| `not_allowed` | The person said no, or turned the switch off |
| `needs_person` | Something only the person can do: allow the assistant, add a video |
| `busy` | The person is dragging or recording, another edit runs, or too many connections |
| `project_changed` | `revision` is not the current one |
| `person_undid` | The person undid this request |
| `stopped` | The person pressed Stop |
| `locked_track` `no_clear_pauses` `model_missing` `sound_not_ready` `timeline_changed` | As named |
| `bad_input` | Values that make no sense in this project, like an id that isn't there |
| `unknown_tool` `other_version` | See above |
| `failed` | Anything else. The project is as it was |

From the helper, when there is no answer to pass on:

| Code | When |
|---|---|
| `not_open` | Nothing listens on the socket |
| `blocked` | The system doesn't let the helper connect: a sandbox, or another user |
| `busy` | Too many calls at once, or no time left when a call's turn came |
| `no_answer` | Connected, but no answer in time |
| `closed` | The connection ended before the answer. The edit may have been made |
| `bad_answer` | Not this protocol, or over 1 MB |
| `bad_input` | The arguments don't fit the tool. Nothing was sent |
| `other_version` | See above |
