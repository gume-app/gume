import SwiftUI
import UniformTypeIdentifiers

struct FormatPanel: View {
    @ObservedObject var editor: Editor

    var body: some View {
        Chips(editor.catalog.choices("aspects"), editor.timeline.aspect) { editor.edit("aspect", ["value": $0]) }
        if let hint = Words.label("aspect_hints.\(editor.timeline.aspect)") {
            Text(hint).font(.footnote).foregroundColor(Palette.muted)
        }
        Heading("Videos of another shape")
        HStack {
            Button("Show whole") { fit(false) }
            Button("Fill the frame") { fit(true) }
        }
        .buttonStyle(FilledButton(isMain: false))
        LiveSlider(label: "Volume of the video", value: editor.timeline.masterVolume, range: 0...2, resting: 1) {
            editor.edit("master_volume", ["volume": $0], live: $1)
        } done: {
            editor.endLive()
        }
    }

    private func fit(_ fill: Bool) { editor.edit("fit", ["ids": editor.timeline.main.map(\.id), "fill": fill]) }
}

struct LibraryPanel: View {
    @ObservedObject var editor: Editor
    let pick: (Target) -> Void

    var body: some View {
        HStack {
            Button("Add videos and photos") { pick(.library) }
            Button("Add sounds") { pick(.audio) }
        }
        .buttonStyle(FilledButton(isMain: false))
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 96, maximum: 140), spacing: 10)], spacing: 12) {
            ForEach(editor.timeline.media) { MediaCard(editor: editor, pictures: editor.pictures, media: $0) }
        }
        if editor.timeline.media.contains(where: { !$0.isUsed }) {
            Button("Remove what isn't used") { editor.edit("remove_unused_media") }.buttonStyle(FilledButton(isMain: false))
        }
    }
}

private struct MediaCard: View {
    @ObservedObject var editor: Editor
    @ObservedObject var pictures: Pictures
    let media: Media
    @State private var isFinding = false
    @State private var isNaming = false
    @State private var name = ""

    var body: some View {
        Menu {
            if media.isMissing { Button("Find the file") { isFinding = true } }
            if media.hasVideo {
                Button("Add at the end") { add(.main) }
                Button("Insert here") { add(.insert) }
                Button("As an overlay") { add(.overlay) }
            }
            if media.hasAudio { Button("Only the sound") { add(.audio) } }
            Button("Rename") {
                name = media.name
                isNaming = true
            }
            Button("Remove, with its clips", role: .destructive) { editor.edit("remove_media", ["media": media.id]) }
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                ZStack {
                    Palette.secondary
                    if let picture = pictures.thumbnails[media.id] {
                        Image(decorative: picture, scale: 1).resizable().scaledToFit()
                    } else {
                        Image(systemName: media.isMissing ? "questionmark" : "music.note").foregroundColor(Palette.muted)
                    }
                }
                .aspectRatio(1.2, contentMode: .fit)
                .clipShape(RoundedRectangle(cornerRadius: 8))
                Text(media.name).font(.caption).lineLimit(1)
                Text(media.isMissing ? String(localized: "Missing") : clockText(media.duration)).font(.caption2)
                    .foregroundColor(media.isMissing ? Palette.destructive : Palette.muted)
            }
            .foregroundColor(Palette.foreground)
        }
        .fileImporter(isPresented: $isFinding, allowedContentTypes: [.movie, .audio, .image]) {
            if case .success(let file) = $0 { editor.relink(media, to: file) }
        }
        .alert("Rename", isPresented: $isNaming) {
            TextField("Name", text: $name)
            Button("OK") { if !name.isEmpty { editor.edit("rename_media", ["media": media.id, "name": name]) } }
            Button("Cancel", role: .cancel) {}
        }
        .onAppear { if media.hasVideo { pictures.readThumbnail(of: media.id) } }
    }

    private func add(_ target: Target) {
        editor.edit("add_media", ["media": media.id, "target": target.rawValue, "at": editor.playhead])
    }
}

struct VoicePanel: View {
    @ObservedObject var editor: Editor
    @State private var isAlone = false

    var body: some View {
        if let voice = editor.voice {
            HStack {
                Circle().fill(Palette.destructive).frame(width: 12, height: 12)
                Text(clockText(voice.seconds)).font(.title2.monospacedDigit())
            }
            ProgressView(value: Double(min(voice.level, 1))).tint(Palette.destructive).accessibilityHidden(true)
            HStack {
                Button("Stop") { editor.stopVoice(keep: true) }.buttonStyle(FilledButton())
                Button("Throw away") { editor.stopVoice(keep: false) }.buttonStyle(FilledButton(isMain: false))
            }
        } else {
            Hint("Speak while the video plays. It starts at the playhead.")
            Toggle("Silence the video while recording", isOn: $isAlone)
            Button {
                Task { await editor.startVoice(alone: isAlone) }
            } label: { Label("Record", systemImage: "mic.fill") }
            .buttonStyle(FilledButton())
            Hint("With headphones, the voice comes out clean of the video's sound.")
        }
    }
}

struct ExportPanel: View {
    @ObservedObject var editor: Editor
    @State private var format = "Mp4"
    @State private var resolution = "P1080"
    @State private var rate = 0
    @State private var quality = "Recommended"
    @State private var gifSize = "Medium"
    @State private var estimate = JSON(nil)
    @State private var isStopping = false

    private var isVideo: Bool { format == "Mp4" || format == "Hevc" }

    private var options: [String: Any] {
        var options: [String: Any] = [
            "format": format, "resolution": resolution, "quality": quality, "gif_size": gifSize,
            "frame_rate": rate == 0 ? NSNull() : rate,
        ]
        if format == "Png" { options["range"] = [editor.playhead, editor.playhead] }
        return options
    }

    var body: some View {
        let job = editor.jobs["export"]
        Group {
            if job.isThere {
                Text(isStopping ? "Stopping…" : "Exporting…").font(.headline)
                ProgressRow(progress: job["progress"].double) {
                    isStopping = true
                    editor.cancel("export")
                }
                .onAppear { UIApplication.shared.isIdleTimerDisabled = true }
                .onDisappear {
                    UIApplication.shared.isIdleTimerDisabled = false
                    isStopping = false
                }
                Hint("Keep Gume open: iOS pauses apps you leave.")
            } else if editor.isSaving {
                HStack(spacing: 12) {
                    ProgressView()
                    Text("Saving to Photos…").font(.headline)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("export-saving")
            } else if let exported = editor.exported {
                result(exported)
            } else {
                settings
            }
        }
    }

    @ViewBuilder private func result(_ exported: Editor.Exported) -> some View {
        switch exported {
        case .saved(let file):
            let isSound = ["m4a", "wav"].contains(file.pathExtension)
            Label(isSound ? "Ready to share" : "Saved to Photos", systemImage: "checkmark.circle.fill")
                .font(.headline).foregroundColor(Palette.primary).accessibilityIdentifier("export-done")
            share(file)
        case .notSaved(let file, let isAllowed):
            Text(isAllowed ? "It could not be saved to Photos." : "Gume may not add to Photos. Allow it in Settings, or share the file.")
            if isAllowed {
                Button("Try again") { Task { await editor.publish(file) } }.buttonStyle(FilledButton())
            } else if let settings = URL(string: UIApplication.openSettingsURLString) {
                Link("Open Settings", destination: settings)
            }
            share(file)
        case .failed(let why):
            Text(why).foregroundColor(Palette.destructive).accessibilityIdentifier("export-failed")
        }
        Button("Export again") { editor.exported = nil }.buttonStyle(FilledButton(isMain: false))
    }

    private func share(_ file: URL) -> some View {
        ShareLink(item: file) { Label("Share", systemImage: "square.and.arrow.up") }.buttonStyle(FilledButton(isMain: false))
    }

    @ViewBuilder private var settings: some View {
        let catalog = editor.catalog
        Chips(catalog.choices("formats"), format) { format = $0 }
        if isVideo || format == "Png" {
            Heading("Resolution")
            Chips(catalog.choices("resolutions"), resolution) { resolution = $0 }
        }
        if isVideo {
            Heading("Frames a second")
            let same = String(localized: "Same (\(Int(editor.timeline.frameRate.rounded())))")
            Chips([(0, same)] + catalog.numbers("frame_rates").map { ($0, "\($0)") }, rate) { rate = $0 }
            Heading("Quality")
            Chips(catalog.choices("export_qualities"), quality) { quality = $0 }
        }
        if format == "Gif" {
            Heading("Size")
            Chips(catalog.choices("gif_sizes"), gifSize) { gifSize = $0 }
        }
        if estimate["needs_fine_model"].isOn {
            Hint("The detailed background removal has to be downloaded first, in Remove background.")
        }
        if estimate["bytes"].isThere {
            let bytes = Int64(estimate["bytes"].double(0))
            let size = "\(estimate["width"].int ?? 0) × \(estimate["height"].int ?? 0)"
            Text(verbatim: (["M4a", "Wav"].contains(format) ? "" : "\(size) · ") + "≈ \(bytes.formatted(.byteCount(style: .file)))")
                .font(.footnote).foregroundColor(Palette.muted)
            if bytes * 2 > Files.room { Text("There may not be room for it on this device.").font(.footnote).foregroundColor(Palette.destructive) }
        }
        Button {
            let kinds = ["Mp4": "mp4", "Hevc": "mp4", "M4a": "m4a", "Wav": "wav", "Gif": "gif", "Png": "png"]
            editor.export(options, extension: kinds[format] ?? "mp4")
        } label: { Label("Export", systemImage: "square.and.arrow.down").frame(maxWidth: .infinity) }
        .buttonStyle(FilledButton())
        .disabled(estimate["needs_fine_model"].isOn)
        .accessibilityIdentifier("start-export")
        .task(id: "\(format) \(resolution) \(rate) \(quality) \(gifSize) \(editor.timeline.edits)") {
            estimate = await editor.estimate(options)
        }
    }
}
