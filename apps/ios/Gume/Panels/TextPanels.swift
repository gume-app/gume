import SwiftUI
import UniformTypeIdentifiers

struct WordsPanel: View {
    @ObservedObject var editor: Editor
    @State private var words = ""
    @State private var shown: Int?
    @FocusState private var isWriting: Bool

    var body: some View {
        let item = editor.timeline.selectedItem
        Group {
            TextField("Your text", text: $words, axis: .vertical)
                .lineLimit(2...5)
                .padding(12)
                .background(Palette.secondary, in: RoundedRectangle(cornerRadius: 10))
                .focused($isWriting)
                .accessibilityIdentifier("words")
                .onChange(of: words) { words in
                    guard let item, item.id == shown, words != item.text else { return }
                    editor.edit("set_text", ["kind": item.kind.rawValue, "id": item.id, "text": words], live: true)
                }
                .onChange(of: isWriting) { if !$0 { editor.endLive() } }
                .onDisappear { if isWriting { editor.endLive() } }
            if item == nil { Hint("Select a text first") }
            Heading("Ready-made looks")
            LooksGrid(editor: editor, pictures: editor.pictures, list: "text_looks") { look in
                editor.edit("apply_text_look", ["look": look])
            }
        }
        .task(id: item?.id) {
            guard let item, item.id != shown else { return }
            words = item.text
            shown = item.id
            isWriting = true
        }
    }
}

struct LooksGrid: View {
    @ObservedObject var editor: Editor
    @ObservedObject var pictures: Pictures
    let list: String
    let choose: (String) -> Void

    var body: some View {
        let choices = editor.catalog.choices(list)
        Cards(choices: choices, chosen: [], isWords: true) { pictures.samples["\(list) \($0)"] } choose: { choose($0) }
            .task(id: choices.count) { if !choices.isEmpty { pictures.readTexts(list, choices.map(\.value)) } }
    }
}

struct TemplatesPanel: View {
    @ObservedObject var editor: Editor

    var body: some View {
        Heading("Captions that follow the voice")
        LooksGrid(editor: editor, pictures: editor.pictures, list: "caption_templates") {
            editor.edit("apply_template", ["template": $0])
        }
        Hint("Goes to the selected captions, or to all of them.")
        if editor.timeline.selectedItem?.kind == .text {
            Heading("Looks for a text")
            LooksGrid(editor: editor, pictures: editor.pictures, list: "text_looks") { editor.edit("apply_text_look", ["look": $0]) }
        }
    }
}

struct TextStylePanel: View {
    @ObservedObject var editor: Editor

    private var style: JSON { editor.timeline.selectedItem?.style ?? JSON(nil) }

    var body: some View {
        letters
        around
    }

    @ViewBuilder private var letters: some View {
        Heading("Font")
        Chips(editor.catalog.choices("fonts"), style["font_family"].string("")) { editor.style("font_family", $0) }
        HStack {
            toggle("bold", "Bold", "bold")
            toggle("italic", "Italic", "italic")
            toggle("textformat.size.larger", "Capitals", "uppercase")
        }
        Chips(editor.catalog.choices("aligns"), style["align"].string("Center")) { editor.style("align", $0) }
        if editor.timeline.selectedItem?.kind == .caption {
            Chips(editor.catalog.choices("positions"), style["position"].string("Bottom")) { editor.style("position", $0) }
        }
        slider("Size", "font_size", editor.catalog.limits("font_size", 8...200), 32) { "\(Int($0))" }
        ColorRow(label: "Color", rgb: style["color"].int ?? 0xFFFFFF) { editor.style("color", $0) }
        slider("Opacity", "opacity", 0...1, 1)
    }

    @ViewBuilder private var around: some View {
        Heading("Outline")
        slider("Width", "stroke_width", editor.catalog.limits("stroke_width", 0...0.3), 0)
        ColorRow(label: "Color", rgb: style["stroke_color"].int ?? 0) { editor.style("stroke_color", $0) }
        on("Background", "background", true)
        if style["background"].raw == nil || style["background"].isOn {
            ColorRow(label: "Color", rgb: style["background_color"].int ?? 0) { editor.style("background_color", $0) }
            slider("Opacity", "background_opacity", 0...1, 0.7)
            slider("Round corners", "background_rounding", 0...1, 0)
            slider("Room around", "background_padding", editor.catalog.limits("background_padding", 0...2), 0)
        }
        on("Shadow", "shadow", false)
        if style["shadow"].isOn {
            ColorRow(label: "Color", rgb: style["shadow_color"].int ?? 0) { editor.style("shadow_color", $0) }
            slider("Distance", "shadow_distance", 0...0.5, 0.08)
            slider("Blur", "shadow_blur", 0...0.5, 0.1)
            slider("Opacity", "shadow_opacity", 0...1, 0.7)
        }
        Heading("Spacing")
        slider("Between letters", "letter_spacing", editor.catalog.limits("letter_spacing", -0.2...2), 0)
        slider("Between lines", "line_spacing", editor.catalog.limits("line_spacing", 0.5...3), 1)
    }

    private func toggle(_ icon: String, _ label: LocalizedStringKey, _ field: String) -> some View {
        IconButton(icon, label) { editor.style(field, !style[field].isOn) }
            .foregroundColor(style[field].isOn ? Palette.primary : Palette.foreground)
            .background(Palette.secondary, in: RoundedRectangle(cornerRadius: 10))
            .accessibilityAddTraits(style[field].isOn ? .isSelected : [])
    }

    private func on(_ label: LocalizedStringKey, _ field: String, _ resting: Bool) -> some View {
        Toggle(label, isOn: Binding(get: { style[field].raw == nil ? resting : style[field].isOn }, set: { editor.style(field, $0) }))
            .font(.subheadline.weight(.semibold))
    }

    private func slider(
        _ label: LocalizedStringKey, _ field: String, _ range: ClosedRange<Double>, _ resting: Double,
        format: @escaping (Double) -> String = LiveSlider.percent
    ) -> some View {
        LiveSlider(label: label, value: style[field].double(resting), range: range, resting: resting, format: format) {
            editor.style(field, $0, live: $1)
        } done: {
            editor.endLive()
        }
    }
}

struct TextMotionPanel: View {
    @ObservedObject var editor: Editor

    var body: some View {
        part("In", "enter", "text_motions", 0.5)
        part("Out", "exit", "text_motions", 0.5)
        part("Loop", "repeat", "text_loops", 1)
        if editor.timeline.selectedItem?.kind == .caption {
            let style = editor.timeline.selectedItem?.style ?? JSON(nil)
            Heading("As it is spoken")
            Chips(editor.catalog.choices("highlights"), style["highlight"].string("None")) { editor.style("highlight", $0) }
            ColorRow(label: "Color", rgb: style["highlight_color"].int ?? 0xFFD60A) { editor.style("highlight_color", $0) }
        }
    }

    @ViewBuilder private func part(_ label: LocalizedStringKey, _ field: String, _ list: String, _ length: Double) -> some View {
        let motion = editor.timeline.selectedItem?.style["animation"] ?? JSON(nil)
        Heading(label)
        Chips(editor.catalog.choices(list), motion[field].string("None")) { editor.style("animation.\(field)", $0) }
        if motion[field].string("None") != "None" {
            LiveSlider(
                label: "Length", value: motion["\(field)_length"].double(length), range: editor.catalog.limits("text_motion", 0.1...3),
                resting: length, format: LiveSlider.seconds
            ) {
                editor.style("animation.\(field)_length", $0, live: $1)
            } done: {
                editor.endLive()
            }
        }
    }
}

struct ShapesPanel: View {
    @ObservedObject var editor: Editor

    var body: some View {
        let item = editor.timeline.selectedItem
        let shape = item?.shape ?? JSON(nil)
        Chips(editor.catalog.choices("shapes"), shape["kind"].string) { kind in
            if shape.isThere { set("kind", kind) } else { editor.edit("add_shape", ["at": editor.playhead, "kind": kind]) }
        }
        if shape.isThere {
            let side = editor.catalog.limits("shape_side", 0.01...2)
            slider("Width", shape, "width", side)
            slider("Height", shape, "height", side)
            Toggle("Filled", isOn: Binding(get: { shape["fill"].isThere }, set: { set("fill", $0 ? 0xFF7A1A : NSNull()) }))
            if let fill = shape["fill"].int { ColorRow(label: "Color", rgb: fill) { set("fill", $0) } }
            slider("Outline", shape, "stroke_width", editor.catalog.limits("shape_stroke", 0...0.1))
            ColorRow(label: "Outline color", rgb: shape["stroke_color"].int ?? 0) { set("stroke_color", $0) }
        } else {
            Hint("Pick one to add it at the playhead.")
        }
    }

    private func set(_ field: String, _ value: Any, live: Bool = false) {
        editor.edit("set_shape", ["shape": [field: value]], live: live)
    }

    private func slider(_ label: LocalizedStringKey, _ shape: JSON, _ field: String, _ range: ClosedRange<Double>) -> some View {
        LiveSlider(label: label, value: shape[field].double(range.lowerBound), range: range) {
            set(field, $0, live: $1)
        } done: {
            editor.endLive()
        }
    }
}

struct CaptionsPanel: View {
    @ObservedObject var editor: Editor

    var body: some View {
        Button {
            editor.edit("add_caption", ["at": editor.playhead, "text": String(localized: "New caption")])
        } label: { Label("Add a caption here", systemImage: "plus") }
        .buttonStyle(FilledButton(isMain: false))
        SubtitleFiles(editor: editor)
        if !editor.timeline.captions.isEmpty { FindAndReplace(editor: editor) }
        if editor.timeline.captions.isEmpty { Hint("No captions yet. Automatic captions writes them from the speech.") }
        LazyVStack(spacing: 8) {
            ForEach(editor.timeline.captions) { CaptionRow(editor: editor, item: $0) }
        }
    }
}

private struct SubtitleFiles: View {
    @ObservedObject var editor: Editor
    @State private var isPicking = false
    @State private var written: URL?

    var body: some View {
        HStack {
            Button("Import an SRT file") { isPicking = true }
                .fileImporter(isPresented: $isPicking, allowedContentTypes: [UTType(filenameExtension: "srt") ?? .plainText, .plainText]) {
                    if case .success(let file) = $0 { editor.importSubtitles(file) }
                }
            if let written {
                ShareLink(item: written) { Label("Share", systemImage: "square.and.arrow.up") }
            } else if !editor.timeline.captions.isEmpty {
                Button("Export an SRT file") { Task { written = await editor.exportSubtitles() } }
            }
        }
        .buttonStyle(FilledButton(isMain: false))
        // An edit makes the file old.
        .onChange(of: editor.timeline.edits) { _ in written = nil }
        if !editor.timeline.captions.isEmpty { Hint("Importing replaces the captions there are now. Undo brings them back.") }
    }
}

private struct FindAndReplace: View {
    @ObservedObject var editor: Editor
    @State private var find = ""
    @State private var with = ""
    @State private var matchCase = false
    @State private var changed: Int?

    var body: some View {
        DisclosureGroup("Find and replace") {
            VStack(alignment: .leading, spacing: 10) {
                TextField("Find", text: $find).textFieldStyle(.roundedBorder)
                TextField("Replace with", text: $with).textFieldStyle(.roundedBorder)
                Toggle("Match upper and lower case", isOn: $matchCase)
                Button("Replace all") {
                    Task { changed = await editor.replaceText(find, with: with, matchCase: matchCase) }
                }
                .buttonStyle(FilledButton(isMain: false)).disabled(find.isEmpty)
                if let changed { Hint("\(changed) replaced") }
            }
            .padding(.top, 8)
        }
        .tint(Palette.foreground)
    }
}

private struct CaptionRow: View {
    @ObservedObject var editor: Editor
    let item: Item
    @State private var words = ""
    @FocusState private var isWriting: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Button(clockText(item.start)) {
                editor.seek(item.start)
                editor.select(item)
            }
            .buttonStyle(.plain).font(.caption.monospacedDigit()).foregroundColor(item.isSelected ? Palette.primary : Palette.muted)
            .frame(minWidth: 52, minHeight: 32, alignment: .leading)
            TextField("Caption", text: $words, axis: .vertical).focused($isWriting).frame(minHeight: 32)
            IconButton("trash", "Delete") {
                Task {
                    await editor.run("select", ["kind": "caption", "id": item.id])
                    editor.edit("delete")
                }
            }
        }
        .padding(.leading, 12).padding(.vertical, 4)
        .background(Palette.secondary.opacity(0.6), in: RoundedRectangle(cornerRadius: 10))
        .onAppear { words = item.text }
        .onChange(of: item.text) { if !isWriting { words = $0 } }
        .onChange(of: isWriting) { isWriting in
            if isWriting { editor.seek(item.start) }
            if !isWriting, words != item.text { editor.edit("set_text", ["kind": "caption", "id": item.id, "text": words]) }
        }
    }
}

/// Writes captions from the speech, on the device itself.
struct AutoCaptionsPanel: View {
    @ObservedObject var editor: Editor
    let show: () -> Void
    @State private var quality: String?
    @State private var language: String?
    @State private var source = "all"
    @State private var wasRunning = false

    var body: some View {
        let job = editor.jobs["captions"]
        Group {
            if job.isThere, !job["done"].isOn {
                Text(stage(job["stage"].string("")))
                ProgressRow(progress: ["downloading", "listening"].contains(job["stage"].string("")) ? job["progress"].double : nil) {
                    editor.cancel("captions")
                }
                Hint("You can go on editing meanwhile.")
            } else {
                options
            }
        }
        .onChange(of: job.isThere) { isRunning in
            if !isRunning, wasRunning, !editor.timeline.captions.isEmpty { show() }
            wasRunning = isRunning
        }
    }

    private func stage(_ name: String) -> LocalizedStringKey {
        switch name {
        case "downloading": return "Downloading the model…"
        case "reading": return "Reading the sound…"
        case "listening": return "Listening…"
        default: return "Starting…"
        }
    }

    @ViewBuilder private var options: some View {
        let models = editor.catalog.choices("caption_qualities")
        let languages = editor.catalog.choices("languages")
        // Most people caption the language their phone speaks.
        let own = Locale.current.language.languageCode?.identifier
        let spoken = language ?? languages.first { $0.value == own }?.value ?? "auto"
        let chosen = quality ?? models.first(where: \.isDownloaded)?.value ?? models.first?.value ?? "Fast"
        HStack {
            Text("Language")
            Spacer()
            Picker("Language", selection: Binding(get: { spoken }, set: { language = $0 })) {
                ForEach(languages) { Text($0.label).tag($0.value) }
            }
        }
        HStack {
            Text("Listen to")
            Spacer()
            Picker("Listen to", selection: $source) {
                Text("Everything").tag("all")
                Text("Main track").tag("main")
                if let clip = editor.timeline.selectedClip { Text(verbatim: clip.name).tag("\(clip.id)") }
            }
        }
        Heading("Quality")
        ForEach(models) { model in
            ModelRow(
                choice: model, isChosen: model.value == chosen, job: editor.jobs["model"], choose: { quality = model.value },
                download: { editor.start("download_model", ["quality": model.value]) }, cancel: { editor.cancel("model") })
        }
        Button("Write the captions") { editor.start("captions", ["quality": chosen, "language": spoken, "source": source]) }
            .buttonStyle(FilledButton())
            .disabled(!editor.timeline.allClips.contains(where: \.hasAudio) || editor.jobs["model"].isThere)
        if !editor.timeline.captions.isEmpty { Hint("The captions there are now will be replaced.") }
        Hint("The speech is heard on this device: nothing is sent anywhere.")
    }
}
