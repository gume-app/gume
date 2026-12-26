import SwiftUI

/// The tracks under a playhead that stays in the middle: a drag moves the
/// time, two fingers zoom, a long press picks a clip up.
struct TimelineView: View {
    @ObservedObject var editor: Editor
    let add: () -> Void
    let transition: (Clip) -> Void

    /// Points a second.
    @State private var zoom = 60.0
    @State private var zoomBefore: Double?
    /// How far the tracks are scrolled down.
    @State private var down = 0.0
    @State private var scrub: Scrub?
    @State private var glide: Task<Void, Never>?

    private struct Scrub { let time: Double; let down: Double; let isAlong: Bool }

    static let ruler = 24.0
    private static let gap = 4.0

    enum Row: Identifiable {
        case items(String, [Item])
        case overlay(Track)
        case main
        case sound(Track)

        var id: String {
            switch self {
            case .items(let name, _): return name
            case .overlay(let track), .sound(let track): return "\(track.id)"
            case .main: return "main"
            }
        }

        var height: Double {
            switch self {
            case .items: return 30
            case .overlay, .sound: return 42
            case .main: return 58
            }
        }
    }

    private var rows: [Row] {
        let timeline = editor.timeline
        return lines("text", timeline.texts) + lines("caption", timeline.captions)
            + timeline.overlays.reversed().map(Row.overlay) + [.main] + timeline.sounds.map(Row.sound)
    }

    /// Those shown at the same time go under each other.
    private func lines(_ name: String, _ items: [Item]) -> [Row] {
        var lines: [[Item]] = []
        for item in items.sorted(by: { $0.start < $1.start }) {
            if let free = lines.firstIndex(where: { $0.last!.end <= item.start + 0.001 }) {
                lines[free].append(item)
            } else {
                lines.append([item])
            }
        }
        return lines.enumerated().map { .items("\(name) \($0.offset)", $0.element) }
    }

    var body: some View {
        GeometryReader { space in
            let rows = rows
            let whole = rows.reduce(0) { $0 + $1.height + Self.gap }
            let room = space.size.height - Self.ruler
            let middle = space.size.width / 2
            let seen = (editor.playhead - middle / zoom)...(editor.playhead + middle / zoom)
            ZStack(alignment: .topLeading) {
                Palette.gutter
                VStack(alignment: .leading, spacing: Self.gap) {
                    ForEach(rows) { row in
                        content(of: row, seen: seen, middle: middle)
                            .frame(width: space.size.width, height: row.height, alignment: .topLeading)
                    }
                }
                .offset(y: Self.ruler + Self.gap - (whole > room ? down : 0) + (whole > room ? 0 : (room - whole) / 2))
                Ruler(seen: seen, zoom: zoom, beats: beats).frame(height: Self.ruler).background(Palette.gutter)
                Rectangle().fill(.white).frame(width: 2).shadow(color: .black.opacity(0.5), radius: 2)
                    .position(x: middle, y: space.size.height / 2).allowsHitTesting(false)
                if editor.timeline.main.isEmpty {
                    Button("Add videos and photos", action: add).buttonStyle(FilledButton())
                        .accessibilityIdentifier("add-first")
                        .position(x: middle, y: Self.ruler + room / 2)
                }
            }
            .clipped()
            .contentShape(Rectangle())
            .onTapGesture { editor.selectNone() }
            .gesture(drag(most: max(whole - room + Self.gap, 0)))
            .simultaneousGesture(pinch)
            .onChange(of: rows.count) { _ in down = min(down, max(whole - room, 0)) }
        }
        // Kept as a group: its name would replace those of the clips in it.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("timeline")
    }

    private var beats: [Double] {
        editor.timeline.allClips.flatMap { clip in clip.beats.map { clip.start + $0 } }
    }

    // MARK: Moving the time

    private func drag(most: Double) -> some Gesture {
        DragGesture(minimumDistance: 5)
            .onChanged { drag in
                if scrub == nil {
                    glide?.cancel()
                    let isAlong = abs(drag.translation.width) >= abs(drag.translation.height) || most <= 0
                    scrub = Scrub(time: editor.playhead, down: down, isAlong: isAlong)
                    if isAlong { editor.isMoving = true }
                }
                guard let scrub else { return }
                if scrub.isAlong {
                    editor.seek(scrub.time - drag.translation.width / zoom)
                } else {
                    down = min(max(scrub.down - drag.translation.height, 0), most)
                }
            }
            .onEnded { drag in
                guard let scrub else { return }
                self.scrub = nil
                guard scrub.isAlong else { return }
                let rest = drag.predictedEndTranslation.width - drag.translation.width
                if abs(rest) > 60 { slide(rest) } else { editor.isMoving = false }
            }
    }

    /// Goes on for a moment after a quick drag.
    private func slide(_ rest: Double) {
        let from = editor.playhead
        glide = Task {
            let start = Date()
            while !Task.isCancelled {
                let along = min(Date().timeIntervalSince(start) / 0.6, 1)
                editor.seek(from - rest / zoom * (1 - pow(1 - along, 3)))
                if along >= 1 { break }
                try? await Task.sleep(nanoseconds: 16_000_000)
            }
            if !Task.isCancelled { editor.isMoving = false }
        }
    }

    private var pinch: some Gesture {
        MagnificationGesture()
            .onChanged { scale in
                let before = zoomBefore ?? zoom
                zoomBefore = before
                zoom = min(max(before * scale, 4), 600)
            }
            .onEnded { _ in zoomBefore = nil }
    }

    // MARK: Rows

    @ViewBuilder private func content(of row: Row, seen: ClosedRange<Double>, middle: Double) -> some View {
        ZStack(alignment: .topLeading) {
            switch row {
            case .items(_, let items):
                ForEach(items.filter { $0.end > seen.lowerBound && $0.start < seen.upperBound }) { item in
                    ItemBlock(item: item, editor: editor, zoom: zoom, height: row.height)
                        .offset(x: place(item.start, middle))
                }
            case .overlay(let track), .sound(let track):
                clips(track.clips, height: row.height, seen: seen, middle: middle)
                    .opacity(track.isHidden || (track.isMuted && track.kind == "audio") ? 0.4 : 1)
            case .main:
                clips(editor.timeline.main, height: row.height, seen: seen, middle: middle)
                    .opacity(editor.timeline.mainTrack.isHidden ? 0.4 : 1)
                cuts(seen: seen, middle: middle, height: row.height)
                if let last = editor.timeline.main.last {
                    Button(action: add) {
                        Image(systemName: "plus").font(.headline).foregroundColor(Palette.onPrimary)
                            .frame(width: 36, height: 36)
                            .background(Palette.primary, in: RoundedRectangle(cornerRadius: 8))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Add")
                    .accessibilityIdentifier("add-more")
                    .offset(x: place(last.end, middle) + 12, y: (row.height - 36) / 2)
                }
            }
        }
    }

    private func place(_ time: Double, _ middle: Double) -> Double { middle + (time - editor.playhead) * zoom }

    private func clips(_ clips: [Clip], height: Double, seen: ClosedRange<Double>, middle: Double) -> some View {
        // The one that is selected stays even out of sight: a finger may hold its end.
        ForEach(clips.filter { ($0.end > seen.lowerBound && $0.start < seen.upperBound) || $0.id == editor.timeline.selected }) {
            clip in
            ClipBlock(clip: clip, editor: editor, pictures: editor.pictures, zoom: zoom, height: height, seen: seen)
                .offset(x: place(clip.start, middle))
                .zIndex(editor.timeline.selection.contains(clip.id) ? 1 : 0)
        }
    }

    private func cuts(seen: ClosedRange<Double>, middle: Double, height: Double) -> some View {
        ForEach(editor.timeline.main.dropLast().filter { seen.contains($0.end) }) { clip in
            Button { transition(clip) } label: {
                Image(systemName: clip.transition == nil ? "plus" : "arrow.left.arrow.right")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundColor(clip.transition == nil ? .black : Palette.onPrimary)
                    .frame(width: 20, height: 20)
                    .background(clip.transition == nil ? .white : Palette.primary, in: RoundedRectangle(cornerRadius: 5))
                    .frame(width: 34, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Transition")
            .offset(x: place(clip.end, middle) - 17, y: (height - 44) / 2)
            .zIndex(2)
        }
    }
}

private struct Ruler: View {
    let seen: ClosedRange<Double>
    let zoom: Double
    let beats: [Double]

    var body: some View {
        Canvas { context, size in
            // Marks no closer than a finger's width.
            let step = [0.1, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600].first { $0 * zoom >= 64 } ?? 1800
            var time = max((seen.lowerBound / step).rounded(.down) * step, 0)
            while time <= seen.upperBound {
                let x = (time - seen.lowerBound) * zoom
                let text = step < 1 ? clockText(time) : String(clockText(time).dropLast(2))
                context.draw(
                    Text(text).font(.system(size: 10).monospacedDigit()).foregroundColor(Palette.muted),
                    at: CGPoint(x: x, y: size.height / 2))
                let dot = CGRect(x: x + step * zoom / 2 - 1, y: size.height / 2 - 1, width: 2, height: 2)
                context.fill(Path(ellipseIn: dot), with: .color(Palette.muted.opacity(0.6)))
                time += step
            }
            for beat in beats where seen.contains(beat) {
                let dot = CGRect(x: (beat - seen.lowerBound) * zoom - 2, y: size.height - 5, width: 4, height: 4)
                context.fill(Path(ellipseIn: dot), with: .color(Palette.primary))
            }
        }
        .accessibilityHidden(true)
    }
}

/// Moments a clip that is moved sticks to: the playhead and other ends.
@MainActor
private func snapped(_ start: Double, length: Double, except id: Int, _ editor: Editor, zoom: Double) -> Double {
    let timeline = editor.timeline
    var places: [Double] = [0, editor.playhead]
    for clip in timeline.allClips where clip.id != id { places += [clip.start, clip.end] + clip.beats.map { clip.start + $0 } }
    for item in timeline.texts + timeline.captions where item.id != id { places += [item.start, item.end] }
    let moves = places.flatMap { [$0 - start, $0 - start - length] }
    guard let nearest = moves.min(by: { abs($0) < abs($1) }), abs(nearest) * zoom < 9 else { return max(start, 0) }
    return max(start + nearest, 0)
}

private struct ClipBlock: View {
    let clip: Clip
    @ObservedObject var editor: Editor
    @ObservedObject var pictures: Pictures
    let zoom: Double
    let height: Double
    let seen: ClosedRange<Double>
    /// How far a long press took it.
    @State private var carried: CGSize?

    private var track: Track? { editor.timeline.track(of: clip) }
    private var isSelected: Bool { editor.timeline.selection.contains(clip.id) }
    private var isSound: Bool { track?.kind == "audio" || !clip.hasVideo }
    private var width: Double { max(clip.duration * zoom, 2) }

    private var color: Color {
        isSound ? Palette.trackAudio : track == nil ? Palette.trackVideo : Palette.trackOverlay
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            color
            Canvas { context, size in draw(&context, size) }
            Text(clip.name).font(.system(size: 10, weight: .medium)).lineLimit(1).padding(.horizontal, 5).padding(.vertical, 2)
                .background(.black.opacity(0.45), in: RoundedRectangle(cornerRadius: 4)).padding(3)
                .frame(maxWidth: width, alignment: .leading)
        }
        .frame(width: width, height: height)
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay {
            if isSelected { RoundedRectangle(cornerRadius: 6).strokeBorder(Palette.primary, lineWidth: 2) }
        }
        .overlay { if isSelected, !isLocked { ends } }
        .contentShape(Rectangle())
        .offset(carried ?? .zero)
        .opacity(carried == nil ? 1 : 0.8)
        .onTapGesture { isSelected ? editor.selectNone() : editor.select(clip) }
        .gesture(carry)
        .onAppear(perform: read)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: clip.name))
        .accessibilityValue(Text(verbatim: clockText(clip.duration)))
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("clip")
    }

    private var isLocked: Bool { (track ?? editor.timeline.mainTrack).isLocked }

    private func read() {
        if !isSound { pictures.readStrip(of: clip.media) }
        if clip.hasAudio { pictures.readWave(of: clip.media) }
        if clip.isHeld { pictures.readThumbnail(of: clip.media) }
    }

    /// Only what is on the screen: a long clip may be many screens wide.
    private func draw(_ context: inout GraphicsContext, _ size: CGSize) {
        let from = max(seen.lowerBound - clip.start, 0) * zoom
        let to = min(seen.upperBound - clip.start, clip.duration) * zoom
        guard to > from else { return }
        if !isSound {
            let strip = pictures.strips[clip.media]
            let still = pictures.thumbnails[clip.media]
            if let first = still ?? strip?.images.first?.value {
                let tile = max(size.height * Double(first.width) / Double(max(first.height, 1)), 8)
                var x = (from / tile).rounded(.down) * tile
                while x < to {
                    let time = clip.source(at: clip.start + (x + tile / 2) / zoom)
                    if let image = still ?? strip?.image(at: time) {
                        context.draw(Image(decorative: image, scale: 1), in: CGRect(x: x, y: 0, width: tile, height: size.height))
                    }
                    x += tile
                }
            }
        }
        if clip.hasAudio, let wave = pictures.waves[clip.media], !wave.isEmpty {
            let tall = isSound ? size.height * 0.8 : size.height * 0.3
            let volume = clip.json["volume"].double(1)
            var path = Path()
            for x in stride(from: from.rounded(.down), to: to, by: 3) {
                let (one, two) = (clip.source(at: clip.start + x / zoom), clip.source(at: clip.start + (x + 3) / zoom))
                let first = Int(min(one, two) * 50)
                let last = max(Int(max(one, two) * 50), first + 1)
                guard first >= 0, first < wave.count else { continue }
                // A few are enough when many fall in one line.
                let part = stride(from: first, to: min(last, wave.count), by: max((last - first) / 8, 1))
                let peak = part.reduce(Float(0)) { max($0, wave[$1]) }
                let line = max(Double(peak) * volume * tall, 1)
                path.addRect(CGRect(x: x, y: size.height - min(line, size.height), width: 2, height: line))
            }
            context.fill(path, with: .color(.white.opacity(isSound ? 0.75 : 0.6)))
        }
        for time in clip.keyframeTimes {
            var mark = Path()
            let (x, y) = (time * zoom, size.height / 2)
            mark.addLines([CGPoint(x: x, y: y - 5), CGPoint(x: x + 5, y: y), CGPoint(x: x, y: y + 5), CGPoint(x: x - 5, y: y)])
            mark.closeSubpath()
            context.fill(mark, with: .color(.white))
        }
    }

    private var ends: some View {
        Ends(height: height) { edge, moved in
            // Speed changes how much of the file a second is, not how far the finger goes.
            editor.edit("trim", ["id": clip.id, "edge": edge, "delta": moved / zoom], live: true)
        } done: {
            editor.endLive()
        }
    }

    // MARK: Carrying

    private var carry: some Gesture {
        LongPressGesture(minimumDuration: 0.3, maximumDistance: 8)
            .sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .global))
            .onChanged { step in
                guard case .second(true, let drag) = step, !isLocked else { return }
                if carried == nil {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    if !isSelected { editor.select(clip) }
                }
                carried = drag?.translation ?? .zero
            }
            .onEnded { _ in
                guard let moved = carried else { return }
                carried = nil
                drop(moved)
            }
    }

    private func drop(_ moved: CGSize) {
        guard abs(moved.width) > 6 || abs(moved.height) > 6 else { return }
        let to = snapped(clip.start + moved.width / zoom, length: clip.duration, except: clip.id, editor, zoom: zoom)
        let main = editor.timeline.main
        // Up from the main track is over it; down on it, back in.
        if track == nil {
            if moved.height < -height * 0.8, clip.hasVideo {
                let place: [String: Any] = ["new_lane": editor.timeline.lanes.count]
                return editor.edit("move_to", ["id": clip.id, "place": place, "start": to])
            }
            let middle = clip.start + moved.width / zoom + clip.duration / 2
            let index = main.filter { $0.id != clip.id && $0.start + $0.duration / 2 < middle }.count
            return editor.edit("move_to", ["id": clip.id, "place": ["at": index], "start": to])
        }
        if track?.kind == "overlay", moved.height > height * 0.8 {
            let index = main.filter { $0.start + $0.duration / 2 < to }.count
            return editor.edit("move_to", ["id": clip.id, "place": ["at": index], "start": to])
        }
        editor.edit("move_lane_clip", ["id": clip.id, "start": to])
    }
}

/// What a finger pulls to trim. They hang a little outside: a short clip can
/// still be touched in the middle.
private struct Ends: View {
    let height: Double
    let change: (String, Double) -> Void
    let done: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            end("start").offset(x: -14)
            Spacer(minLength: 0)
            end("end").offset(x: 14)
        }
        // Never narrower than both, whatever the clip is.
        .fixedSize(horizontal: false, vertical: true)
    }

    private func end(_ edge: String) -> some View {
        RoundedRectangle(cornerRadius: 4).fill(Palette.primary).frame(width: 14, height: height)
            .overlay(Capsule().fill(Palette.onPrimary).frame(width: 2.5, height: 16))
            .frame(width: 28)
            .contentShape(Rectangle())
            .highPriorityGesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { change(edge, $0.translation.width) }
                    .onEnded { _ in done() }
            )
            .accessibilityLabel(edge == "start" ? "Start" : "End")
            .accessibilityIdentifier("trim-\(edge)")
    }
}

private struct ItemBlock: View {
    let item: Item
    @ObservedObject var editor: Editor
    let zoom: Double
    let height: Double
    @State private var carried: Double?

    private var width: Double { max((item.end - item.start) * zoom, 2) }

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: item.shape.isThere ? "star" : item.kind == .text ? "textformat" : "captions.bubble").font(.system(size: 10))
            Text(item.title).font(.system(size: 11)).lineLimit(1)
        }
        .padding(.horizontal, 6)
        .frame(width: width, height: height, alignment: .leading)
        .background(item.kind == .text ? Palette.trackText : Palette.trackCaption)
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay {
            if item.isSelected { RoundedRectangle(cornerRadius: 6).strokeBorder(.white, lineWidth: 1.5) }
        }
        .overlay {
            if item.isSelected {
                Ends(height: height) { edge, moved in
                    editor.edit(
                        "trim_item", ["kind": item.kind.rawValue, "id": item.id, "edge": edge, "delta": moved / zoom], live: true)
                } done: {
                    editor.endLive()
                }
            }
        }
        .contentShape(Rectangle())
        .offset(x: carried ?? 0)
        .opacity(carried == nil ? 1 : 0.8)
        .onTapGesture { item.isSelected ? editor.selectNone() : editor.select(item) }
        .gesture(carry)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: item.title))
        .accessibilityAddTraits(item.isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier(item.kind.rawValue)
    }

    private var carry: some Gesture {
        LongPressGesture(minimumDuration: 0.3, maximumDistance: 8)
            .sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .global))
            .onChanged { step in
                guard case .second(true, let drag) = step else { return }
                if carried == nil { UIImpactFeedbackGenerator(style: .medium).impactOccurred() }
                carried = drag?.translation.width ?? 0
            }
            .onEnded { _ in
                guard let moved = carried else { return }
                carried = nil
                guard abs(moved) > 4 else { return }
                let length = item.end - item.start
                let start = snapped(item.start + moved / zoom, length: length, except: item.id, editor, zoom: zoom)
                editor.edit("set_item_span", ["kind": item.kind.rawValue, "id": item.id, "start": start, "end": start + length])
            }
    }
}
