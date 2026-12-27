# Gume for the Mac App Store

The same app as the one on GitHub, built with `--features mac-store` and run in Apple's sandbox. Without
the feature nothing here is compiled, so the GitHub version stays as it is.

```sh
cargo build --release --features gume-desktop/mac-store -p gume-desktop
FFMPEG_DIR=<ffmpeg> apps/desktop/packaging/macos/store/package.sh 0.13.2 <folder> target/release/gume-desktop
```

On a Mac without Xcode add `gume-desktop/runtime-shaders`. `package.sh` tells at its top how to join both
processors and sign for the store; without certificates it signs "ad hoc", which runs here in the real sandbox.

## What is different

| | On GitHub | In the store |
|---|---|---|
| New versions | A notice in the app | The store updates it |
| Files used by a project | Opened by their path | A bookmark of each is kept in the app's folder, so the project opens again (`src/mac_store.rs`, `editor::paths::Access`) |
| Saving and exporting | Through a file beside the target | Through the folder macOS gives for replacing a file |
| Assistants (MCP) | "Connect an assistant" | Not there: another program can't reach into the sandbox |
| Resizing by a corner | Diagonal cursor | A cross: the diagonal ones are Apple's private names, refused in review |
| `.opencut` projects | Opened from Finder | Not listed |

## Permissions asked (`Gume.entitlements`)

- **Files the person picks**, to read and write, and bookmarks of them.
- **Microphone**, for voice-overs. macOS asks the person the first time.
- **Outgoing connections**, to download the caption and background models.

Projects of the GitHub version are opened with "Open project"; its list of recent projects is not carried
over, because the store's app can't read the other's folder.
