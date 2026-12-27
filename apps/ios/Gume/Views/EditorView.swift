import PhotosUI
import SwiftUI

/// What the tools open beside the picture.
enum Panel: String, Identifiable {
    case format, export, words, textStyle, templates, shapes, textMotion, captions, autoCaptions, voice, library
    case speed, volume, sound, adjust, filters, effects, animations, transition, transform, background, blend, mask
    case chroma, cutout, keyframes
    var id: String { rawValue }
}

struct EditorView: View {
    @ObservedObject var editor: Editor
    let close: () -> Void
    @State private var panel: Panel?
    @State private var picking: Target?
    @State private var replacing: Clip?
    @State private var picked: [PhotosPickerItem] = []
    @State private var isPicking = false
    @State private var isPickingFile = false
    @State private var isFull = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
        GeometryReader { space in
            let isWide = space.size.width > space.size.height || space.size.width > 700
            VStack(spacing: 0) {
                if !isFull { top }
                if isWide { wide(space.size) } else { tall(space.size) }
            }
        }
        .overlay(alignment: .top) { notice }
        .overlay { if editor.importing > 0 { busy("Adding your files…") } }
        .photosPicker(
            isPresented: $isPicking, selection: $picked, maxSelectionCount: replacing == nil ? 50 : 1,
            selectionBehavior: .ordered, matching: .any(of: [.videos, .images]), preferredItemEncoding: .current
        )
        .fileImporter(
            isPresented: $isPickingFile, allowedContentTypes: picking == .audio ? [.audio, .movie] : [.movie, .audio, .image],
            allowsMultipleSelection: true
        ) { result in
            guard case .success(let files) = result, let target = picking else { return }
            editor.bring(files.count, to: target) { index in try await Task.detached { try Files.bring(files[index]) }.value }
        }
        .onChange(of: picked) { items in
            guard !items.isEmpty else { return }
            picked = []
            if let clip = replacing {
                replacing = nil
                Task { if let file = try? await items[0].loadTransferable(type: Picked.self) { editor.replace(clip, with: file.file) } }
            } else if let target = picking {
                editor.bring(items.count, to: target) { try await items[$0].loadTransferable(type: Picked.self)?.file }
            }
        }
        #if targetEnvironment(macCatalyst)
        // For trying the app on a Mac without going through its Photos.
        .task {
            guard let path = ProcessInfo.processInfo.environment["GUME_TRY"], editor.isNew else { return }
            editor.bring(1, to: .main) { _ in try Files.bring(URL(fileURLWithPath: path)) }
        }
        #endif
        .onChange(of: phase) { phase in
            // The app may be ended at any time from here on.
            if phase != .active { editor.pause() }
            if phase == .background { Task { await editor.save() } }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didReceiveMemoryWarningNotification)) { _ in
            editor.pictures.forget()
        }
        .onChange(of: editor.timeline.selected) { _ in dropPanel() }
        .onChange(of: editor.timeline.selectedItem?.id) { _ in dropPanel() }
        .persistentSystemOverlays(isFull ? .hidden : .automatic)
        .statusBarHidden(isFull)
    }

    /// A panel about a clip closes when none is selected.
    private func dropPanel() {
        guard let panel, !editor.timeline.hasSelection else { return }
        let staying: [Panel] = [.format, .export, .words, .shapes, .templates, .captions, .autoCaptions, .voice, .library, .transition]
        if !staying.contains(panel) { self.panel = nil }
    }

    private var top: some View {
        HStack(spacing: 2) {
            IconButton("chevron.left", "Back", action: close).accessibilityIdentifier("back")
            Spacer()
            IconButton("arrow.uturn.backward", "Undo", action: editor.undo).disabled(!editor.timeline.canUndo)
                .opacity(editor.timeline.canUndo ? 1 : 0.35)
            IconButton("arrow.uturn.forward", "Redo", action: editor.redo).disabled(!editor.timeline.canRedo)
                .opacity(editor.timeline.canRedo ? 1 : 0.35)
            Button("Export") { panel = .export }
                .buttonStyle(FilledButton())
                .disabled(editor.timeline.duration <= 0)
                .accessibilityIdentifier("export")
                .padding(.leading, 8)
        }
        .padding(.horizontal, 8)
        .frame(height: 52)
    }

    private func tall(_ size: CGSize) -> some View {
        VStack(spacing: 0) {
            PreviewView(editor: editor)
            transport
            if !isFull {
                if let panel {
                    PanelView(panel: $panel, shown: panel, editor: editor, pick: pick)
                        .frame(height: max(size.height * 0.42, 260))
                } else {
                    TimelineView(editor: editor, add: { pick(.main) }, transition: transition)
                        .frame(height: max(size.height * 0.34, 200))
                    tools
                }
            }
        }
    }

    private func wide(_ size: CGSize) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    PreviewView(editor: editor)
                    transport
                }
                if let panel, !isFull {
                    PanelView(panel: $panel, shown: panel, editor: editor, pick: pick)
                        .frame(width: min(max(size.width * 0.36, 300), 400))
                }
            }
            if !isFull {
                // A phone on its side has room for one or the other.
                if panel == nil || size.height > 600 {
                    TimelineView(editor: editor, add: { pick(.main) }, transition: transition)
                        .frame(height: size.height * (size.height > 600 ? 0.36 : 0.3))
                    tools
                }
            }
        }
    }

    private var transport: some View {
        ZStack {
            HStack {
                Text(verbatim: "\(clockText(editor.playhead)) / \(clockText(editor.timeline.duration))")
                    .font(.caption.monospacedDigit()).foregroundColor(Palette.muted)
                    .accessibilityIdentifier("time")
                Spacer()
                IconButton(isFull ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right", "Full screen") {
                    isFull.toggle()
                }
            }
            IconButton(editor.isPlaying ? "pause.fill" : "play.fill", editor.isPlaying ? "Pause" : "Play") {
                editor.isPlaying ? editor.pause() : editor.play()
            }
            .accessibilityIdentifier("play")
        }
        .padding(.horizontal, 12)
        .frame(height: 44)
    }

    @ViewBuilder private var notice: some View {
        if let message = editor.message {
            Text(message).font(.subheadline).padding(.horizontal, 16).padding(.vertical, 12)
                .background(Palette.popover, in: RoundedRectangle(cornerRadius: 12))
                .shadow(radius: 8)
                .padding(.top, 60).padding(.horizontal, 20)
                .onTapGesture { editor.message = nil }
                .task(id: message) {
                    UIAccessibility.post(notification: .announcement, argument: message)
                    try? await Task.sleep(nanoseconds: 4_000_000_000)
                    if !Task.isCancelled { editor.message = nil }
                }
        }
    }

    private func busy(_ text: LocalizedStringKey) -> some View {
        ZStack {
            Color.black.opacity(0.5).ignoresSafeArea()
            VStack(spacing: 14) {
                ProgressView()
                Text(text).font(.subheadline)
            }
            .padding(28)
            .background(Palette.popover, in: RoundedRectangle(cornerRadius: 16))
        }
    }

    // MARK: Tools

    private func pick(_ target: Target) {
        picking = target
        replacing = nil
        if target == .audio { isPickingFile = true } else { isPicking = true }
    }

    private func transition(after clip: Clip) {
        editor.select(clip)
        panel = .transition
    }

    private var tools: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 0) {
                if let clip = editor.timeline.selectedClip {
                    back
                    clipTools(clip)
                } else if let item = editor.timeline.selectedItem {
                    back
                    itemTools(item)
                } else {
                    mainTools
                }
            }
            .padding(.horizontal, 6)
        }
        .frame(height: 62)
        .background(Palette.card.ignoresSafeArea(edges: .bottom))
    }

    private var back: some View {
        IconButton("chevron.down", "Done", action: editor.selectNone)
    }

    private func tool(_ icon: String, _ label: LocalizedStringKey, isOn: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 4) {
                Image(systemName: icon).font(.system(size: 19)).frame(height: 24)
                Text(label).font(.system(size: 11)).lineLimit(1)
            }
            .frame(minWidth: 62, minHeight: 54)
            .padding(.horizontal, 3)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundColor(isOn ? Palette.primary : Palette.foreground)
    }

    private func tool(_ icon: String, _ label: LocalizedStringKey, _ opens: Panel) -> some View {
        tool(icon, label) { panel = opens }
    }

    /// The looks belong to a clip: the one at the playhead, when none is selected.
    private func toolHere(_ icon: String, _ label: LocalizedStringKey, _ opens: Panel?) -> some View {
        tool(icon, label) {
            guard let clip = editor.timeline.mainClip(at: editor.playhead) else { return }
            editor.select(clip)
            panel = opens
        }
    }

    @ViewBuilder private var mainTools: some View {
        Group {
            tool("plus.rectangle.on.rectangle", "Add") { pick(.main) }
            if !editor.timeline.main.isEmpty { toolHere("scissors", "Edit", nil) }
            if editor.timeline.canPaste { paste }
            tool("folder", "Media", .library)
            tool("music.note", "Music") { pick(.audio) }
            tool("mic", "Voice", .voice)
            tool("textformat", "Text") { addText() }
            tool("captions.bubble", "Captions", .autoCaptions)
        }
        Group {
            tool("list.bullet", "Caption list", .captions)
            tool("square.stack.3d.up", "Overlay") { pick(.overlay) }
            tool("star", "Shapes", .shapes)
            if !editor.timeline.main.isEmpty {
                toolHere("wand.and.stars", "Effects", .effects)
                toolHere("camera.filters", "Filters", .filters)
                toolHere("slider.horizontal.3", "Adjust", .adjust)
            }
            tool("aspectratio", "Format", .format)
            if editor.timeline.duration > 0 {
                tool("square.split.2x1", "Split all") { editor.edit("split_all", ["at": editor.playhead]) }
            }
        }
    }

    private var paste: some View {
        tool("doc.on.clipboard", "Paste") { editor.edit("paste", ["at": editor.playhead]) }
    }

    private func addText() {
        Task {
            await editor.run("add_text", ["at": editor.playhead, "text": String(localized: "Your text")])
            panel = .words
        }
    }

    @ViewBuilder private func clipTools(_ clip: Clip) -> some View {
        let track = editor.timeline.track(of: clip)
        let isSeen = clip.hasVideo && track?.kind != "audio"
        let isMain = track == nil
        Group {
            tool("square.split.2x1", "Split", action: editor.split).accessibilityIdentifier("split")
            tool("trash", "Delete") { editor.edit("delete") }.accessibilityIdentifier("delete")
            tool("arrow.left.to.line", "Trim start") { editor.trim("start") }
            tool("arrow.right.to.line", "Trim end") { editor.trim("end") }
            if !clip.isHeld { tool("gauge.medium", "Speed", .speed) }
            if clip.hasAudio { tool("speaker.wave.2", "Volume", .volume) }
        }
        if isSeen {
            Group {
                tool("person.crop.rectangle", "Remove background", .cutout)
                tool("sparkles", "Animations", .animations)
                if isMain, clip.id != editor.timeline.main.last?.id { tool("arrow.left.arrow.right", "Transition", .transition) }
                tool("crop.rotate", "Transform", .transform)
                tool("camera.filters", "Filters", .filters)
                tool("slider.horizontal.3", "Adjust", .adjust)
                tool("wand.and.stars", "Effects", .effects)
            }
            Group {
                tool("circle.lefthalf.filled", "Blend", .blend)
                tool("circle.dashed", "Mask", .mask)
                tool("eyedropper", "Green screen", .chroma)
                if isMain { tool("paintbrush", "Background", .background) }
            }
        }
        Group {
            tool("diamond", "Keyframes", .keyframes)
            if clip.hasAudio { tool("waveform", "Sound", .sound) }
            if let track, track.kind == "audio" {
                tool("person.wave.2", "Duck", isOn: track.ducks) { editor.set(track, ["duck": !track.ducks]) }
            }
            if clip.json["can_detach_audio"].isOn {
                tool("scissors.badge.ellipsis", "Detach sound") { editor.edit("detach_audio", ["id": clip.id]) }
            }
            if isSeen, !clip.isHeld {
                tool("backward", "Reverse", isOn: clip.isReversed) {
                    editor.edit("reverse", ["id": clip.id, "on": !clip.isReversed, "together": true])
                }
                if isMain { tool("snowflake", "Freeze") { editor.edit("freeze", ["at": editor.playhead]) } }
            }
            if isSeen, isMain {
                tool("square.stack.3d.up", "To overlay") {
                    editor.edit("move_to", ["id": clip.id, "place": ["new_lane": editor.timeline.lanes.count], "start": clip.start])
                }
            }
        }
        Group {
            tool("arrow.triangle.2.circlepath", "Replace") {
                replacing = clip
                isPicking = true
            }
            tool("plus.square.on.square", "Duplicate") { editor.edit("duplicate") }
            tool("doc.on.doc", "Copy") { editor.edit("copy") }
            if editor.timeline.canPaste { paste }
        }
    }

    @ViewBuilder private func itemTools(_ item: Item) -> some View {
        Group {
            if item.shape.isThere {
                tool("star", "Shape", .shapes)
            } else {
                tool("pencil", "Edit text", .words)
                tool("paintpalette", "Style", .textStyle)
                tool("swatchpalette", "Templates", .templates)
            }
            tool("sparkles", "Animations", .textMotion)
            tool("square.split.2x1", "Split") {
                editor.edit("split_item", ["kind": item.kind.rawValue, "id": item.id, "at": editor.playhead])
            }
            tool("arrow.left.to.line", "Trim start") { editor.trim("start") }
            tool("arrow.right.to.line", "Trim end") { editor.trim("end") }
            tool("plus.square.on.square", "Duplicate") { editor.edit("duplicate") }
        }
        tool("doc.on.doc", "Copy") { editor.edit("copy") }
        if editor.timeline.canPaste { paste }
        tool("trash", "Delete") { editor.edit("delete") }
    }
}
