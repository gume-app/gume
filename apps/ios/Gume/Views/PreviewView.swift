import SwiftUI

/// The picture, and fingers on it: a touch selects, a drag moves, two fingers
/// make larger and turn.
struct PreviewView: View {
    @ObservedObject var editor: Editor
    /// What the drag going on began with.
    @State private var held: Held?
    @Environment(\.displayScale) private var scale

    private struct Held {
        let box: Editor.Box
        /// In fractions of the frame.
        var move = CGPoint.zero
        var zoom = 1.0
        var turn = 0.0
        let isMain: Bool
        /// Its own size and turn before.
        let size: Double
        let rotation: Double
        let offset: CGPoint
    }

    var body: some View {
        GeometryReader { space in
            let frame = fitted(editor.timeline.size, in: space.size)
            ZStack {
                Color.black
                if let picture = editor.preview {
                    Image(decorative: picture, scale: 1).resizable()
                }
                if let box = selectedBox, !editor.isPlaying { outline(box, in: frame) }
            }
            .frame(width: frame.width, height: frame.height)
            .contentShape(Rectangle())
            .gesture(drag(in: frame).simultaneously(with: pinch).simultaneously(with: turn))
            .simultaneousGesture(SpatialTapGesture().onEnded { touch($0.location, in: frame) })
            .position(x: space.size.width / 2, y: space.size.height / 2)
            .onAppear { editor.shownSide = Int(max(frame.width, frame.height) * scale) }
            .onChange(of: frame) { editor.shownSide = Int(max($0.width, $0.height) * scale); editor.refresh() }
        }
        .background(Palette.gutter)
        .clipped()
        .accessibilityElement()
        .accessibilityLabel("Preview")
        .accessibilityIdentifier("preview")
    }

    private func fitted(_ size: CGSize, in space: CGSize) -> CGSize {
        let scale = max(min(space.width / max(size.width, 1), space.height / max(size.height, 1)), 0)
        return CGSize(width: size.width * scale, height: size.height * scale)
    }

    private var selectedBox: Editor.Box? {
        if let item = editor.timeline.selectedItem {
            return editor.boxes.last { $0.id == item.id && $0.kind == (item.kind == .text ? .text : .caption) }
        }
        return editor.timeline.selectedClip.flatMap { clip in editor.boxes.last { $0.id == clip.id && $0.kind == .clip } }
    }

    private func outline(_ box: Editor.Box, in frame: CGSize) -> some View {
        RoundedRectangle(cornerRadius: 2)
            .stroke(Palette.primary, lineWidth: 1.5)
            .frame(width: box.size.width * frame.width, height: box.size.height * frame.height)
            .rotationEffect(.degrees(box.rotation))
            .position(x: box.center.x * frame.width, y: box.center.y * frame.height)
            .allowsHitTesting(false)
    }

    private func box(at point: CGPoint, in frame: CGSize) -> Editor.Box? {
        editor.boxes.last { box in
            let (x, y) = (point.x - box.center.x * frame.width, point.y - box.center.y * frame.height)
            let turn: CGFloat = -box.rotation * .pi / 180
            let along = CGPoint(x: x * cos(turn) - y * sin(turn), y: x * sin(turn) + y * cos(turn))
            // Small texts can still be touched.
            return abs(along.x) <= max(box.size.width * frame.width, 44) / 2
                && abs(along.y) <= max(box.size.height * frame.height, 44) / 2
        }
    }

    private func touch(_ point: CGPoint, in frame: CGSize) {
        guard !editor.isPlaying else { return editor.pause() }
        guard let box = box(at: point, in: frame) else { return editor.selectNone() }
        let kind = box.kind == .clip ? "clip" : box.kind == .text ? "text" : "caption"
        editor.edit("select", ["kind": kind, "id": box.id])
    }

    // MARK: Changing it

    private func hold() -> Held? {
        guard let box = selectedBox, !editor.isPlaying else { return nil }
        editor.wantsBoxes = true
        if box.kind == .clip {
            guard let clip = editor.timeline.selectedClip else { return nil }
            let isMain = editor.timeline.isOnMain(clip)
            let time = editor.playhead
            return Held(
                box: box, isMain: isMain, size: clip.value("Zoom", at: time).x,
                rotation: clip.value("Rotation", at: time).x, offset: clip.value("Offset", at: time))
        }
        let style = editor.timeline.selectedItem?.style ?? JSON(nil)
        return Held(box: box, isMain: false, size: style["scale"].double(1), rotation: style["rotation"].double(0), offset: .zero)
    }

    private func change(_ change: (inout Held) -> Void) {
        guard var now = held ?? hold() else { return }
        change(&now)
        held = now
        let id = now.box.id
        let move = now.move
        if now.box.kind == .clip {
            let limits = editor.catalog.limits("zoom", 0.1...10)
            let zoom = min(max(now.size * now.zoom, limits.lowerBound), limits.upperBound)
            // The middle draws a little, so it is easy to come back to.
            func near(_ value: Double) -> Double { abs(value) < 0.012 ? 0 : value }
            let look: [String: Any] = [
                "offset": [near(now.offset.x + move.x), near(now.offset.y + move.y)], "zoom": zoom,
                "rotation": straight(now.rotation + now.turn),
            ]
            editor.edit("set_look", ["id": id, "look": look, "at": editor.playhead], live: true)
        } else {
            let kind = now.box.kind == .text ? "text" : "caption"
            if now.zoom != 1 || now.turn != 0 {
                let limits = editor.catalog.limits("text_scale", 0.2...5)
                let size = min(max(now.size * now.zoom, limits.lowerBound), limits.upperBound)
                let style: [String: Any] = ["scale": size, "rotation": straight(now.rotation + now.turn)]
                editor.edit("set_style", ["style": style, "kind": kind, "id": id], live: true)
            } else {
                let place = CGPoint(x: now.box.center.x + move.x, y: now.box.center.y + move.y)
                let x = abs(place.x - 0.5) < 0.012 ? 0.5 : place.x
                editor.edit("move_text", ["kind": kind, "id": id, "x": x, "y": place.y], live: true)
            }
        }
    }

    /// Straight is easy to come back to.
    private func straight(_ degrees: Double) -> Double {
        let near = (degrees / 90).rounded() * 90
        return abs(degrees - near) < 3 ? near : degrees
    }

    private func letGo() {
        guard held != nil else { return }
        held = nil
        editor.wantsBoxes = false
        editor.endLive()
    }

    private func drag(in frame: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 6)
            .onChanged { drag in 
                change {
                    $0.move = CGPoint(x: drag.translation.width / frame.width, y: drag.translation.height / frame.height)
                }
             }
            .onEnded { _ in letGo() }
    }

    private var pinch: some Gesture {
        MagnificationGesture()
            .onChanged { zoom in change { $0.zoom = zoom } }
            .onEnded { _ in letGo() }
    }

    private var turn: some Gesture {
        RotationGesture(minimumAngleDelta: .degrees(4))
            .onChanged { angle in change { $0.turn = angle.degrees } }
            .onEnded { _ in letGo() }
    }
}
