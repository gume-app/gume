import SwiftUI

/// A slider for a part of the clip's look, by its path.
private struct LookSlider: View {
    @ObservedObject var editor: Editor
    let clip: Clip
    let label: LocalizedStringKey
    let path: String
    var range = -1.0...1.0
    var resting = 0.0
    var format: (Double) -> String = LiveSlider.percent
    /// Those with keyframes show what is at the playhead.
    var property: String?

    var body: some View {
        let value = property.map { clip.value($0, at: editor.playhead).x } ?? clip.look.at(path).double(resting)
        LiveSlider(label: label, value: value, range: range, resting: resting, format: format) {
            editor.look(clip, path, $0, live: $1)
        } done: {
            editor.endLive()
        }
    }
}

struct SpeedPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        Chips([0.25, 0.5, 1, 1.5, 2, 3, 5].map { ($0, "\(Double($0).formatted())×") }, clip.speed) { set($0, live: false) }
        LiveSlider(
            // Half as fast is as far from normal as twice.
            label: "Speed", value: log2(clip.speed),
            range: log2(limits.lowerBound)...log2(limits.upperBound), resting: 0, format: { LiveSlider.times(pow(2, $0)) }
        ) {
            set((pow(2, $0) * 20).rounded() / 20, live: $1)
        } done: {
            editor.endLive()
        }
        if clip.json["can_speed_picture_only"].isOn {
            Toggle("Only the picture", isOn: Binding(get: { clip.json["picture_speed"].isThere }, set: { on in
                editor.edit("picture_speed", ["id": clip.id, "on": on, "together": true])
            }))
            Hint("The sound keeps its own pace.")
        }
    }

    private var limits: ClosedRange<Double> { editor.catalog.limits("speed", 0.1...10) }

    private func set(_ speed: Double, live: Bool) {
        let speed = min(max(speed, limits.lowerBound), limits.upperBound)
        editor.edit("speed", ["id": clip.id, "value": speed, "together": true, "rejoin": speed == 1], live: live)
    }
}

struct VolumePanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        LiveSlider(label: "Volume", value: clip.value("Volume", at: editor.playhead).x, range: 0...2, resting: 1) {
            editor.edit("set_volume_at", ["id": clip.id, "volume": $0, "at": editor.playhead, "together": true], live: $1)
        } done: {
            editor.endLive()
        }
        fade("Fade in", "fade_in", "in")
        fade("Fade out", "fade_out", "out")
        if let track = editor.timeline.track(of: clip) ?? Optional(editor.timeline.mainTrack) {
            Toggle("Mute this track", isOn: Binding(get: { track.isMuted }, set: { editor.set(track, ["muted": $0]) }))
        }
    }

    private func fade(_ label: LocalizedStringKey, _ field: String, _ name: String) -> some View {
        let other = name == "in" ? ("out", "fade_out") : ("in", "fade_in")
        return LiveSlider(
            label: label, value: clip.json[field].double(0), range: 0...min(editor.catalog.limits("fade", 0...10).upperBound, max(clip.duration, 0.1)),
            resting: 0, format: LiveSlider.seconds
        ) {
            editor.edit("fades", ["id": clip.id, name: $0, other.0: clip.json[other.1].double(0)], live: $1)
        } done: {
            editor.endLive()
        }
    }
}

struct SoundPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        slider("Reduce noise", "denoise", 0...1)
        Toggle("Even out the volume", isOn: Binding(get: { clip.sound["normalize"].isOn }, set: { on in
            editor.start("normalize", ["id": clip.id, "on": on, "together": true])
        }))
        if clip.json["measuring"].isOn { Hint("Listening to it…") }
        Heading("Voice")
        Chips(editor.catalog.choices("voices"), clip.sound["voice"].string("None")) { set("voice", $0) }
        Heading("Equalizer")
        Chips(editor.catalog.choices("equalizers"), clip.sound["equalizer"].string("Flat")) { set("equalizer", $0) }
        slider("Left and right", "pan", -1...1)
        Toggle("Show the beats", isOn: Binding(get: { clip.json["beats_shown"].isOn }, set: { on in
            editor.start("beats", ["id": clip.id, "on": on])
        }))
        Hint("Clips you move stick to the beats of the music.")
    }

    private func set(_ field: String, _ value: Any, live: Bool = false) {
        editor.edit("set_sound", ["id": clip.id, "sound": [field: value], "together": true], live: live)
    }

    private func slider(_ label: LocalizedStringKey, _ field: String, _ range: ClosedRange<Double>) -> some View {
        LiveSlider(label: label, value: clip.sound[field].double(0), range: range, resting: 0) {
            set(field, $0, live: $1)
        } done: {
            editor.endLive()
        }
    }
}

struct AdjustPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    private static let parts: [(LocalizedStringKey, String, Double)] = [
        ("Brightness", "brightness", -1), ("Contrast", "contrast", -1), ("Saturation", "saturation", -1),
        ("Temperature", "temperature", -1), ("Tint", "tint", -1), ("Highlights", "highlights", -1),
        ("Shadows", "shadows", -1), ("Hue", "hue", -1), ("Fade", "fade", 0), ("Vignette", "vignette", 0),
    ]

    var body: some View {
        ForEach(Self.parts, id: \.1) { label, name, least in
            LookSlider(editor: editor, clip: clip, label: label, path: "color.\(name)", range: least...1)
        }
        HStack {
            Button("Reset") {
                let resting = Dictionary(uniqueKeysWithValues: Self.parts.map { ($0.1, 0.0) })
                editor.look(clip, "color", resting)
            }
            .buttonStyle(FilledButton(isMain: false))
            Button("Apply to all clips") { editor.edit("colors_to_all", ["id": clip.id]) }.buttonStyle(FilledButton(isMain: false))
        }
    }
}

struct FiltersPanel: View {
    @ObservedObject var editor: Editor
    @ObservedObject var pictures: Pictures
    let clip: Clip

    var body: some View {
        let filters = editor.catalog.choices("filters")
        let chosen = clip.look["filter"]["kind"].string
        if chosen != nil {
            LiveSlider(label: "Strength", value: clip.look["filter"]["strength"].double(1), range: 0...1, resting: 1) {
                editor.look(clip, "filter.strength", $0, live: $1)
            } done: {
                editor.endLive()
            }
            Button("Remove the filter") { editor.look(clip, "filter", nil) }.buttonStyle(FilledButton(isMain: false))
        }
        Cards(choices: filters, chosen: Set([chosen].compactMap { $0 })) {
            pictures.samples["filters \($0) \(clip.media)"]
        } choose: {
            let strength = clip.look["filter"]["strength"].double(1)
            editor.look(clip, "filter", $0 == chosen ? nil : ["kind": $0, "strength": strength] as [String: Any])
        }
        .task(id: "\(clip.media) \(filters.count)") { pictures.readSamples("filters", filters.map(\.value), on: clip.media) }
    }
}

struct EffectsPanel: View {
    @ObservedObject var editor: Editor
    @ObservedObject var pictures: Pictures
    let clip: Clip

    private var effects: [(String, Double)] {
        clip.json["effects"].list.map { ($0["kind"].string(""), $0["intensity"].double(0.5)) }
    }

    private func set(_ effects: [(String, Double)], live: Bool = false) {
        editor.edit("set_effects", ["id": clip.id, "effects": effects.map { ["kind": $0.0, "intensity": $0.1] as [String: Any] }], live: live)
    }

    var body: some View {
        let choices = editor.catalog.choices("effects")
        ForEach(effects, id: \.0) { kind, intensity in
            LiveSlider(label: LocalizedStringKey(choices.first { $0.value == kind }?.label ?? kind), value: intensity, range: 0...1) {
                value, live in
                set(effects.map { $0.0 == kind ? (kind, value) : $0 }, live: live)
            } done: {
                editor.endLive()
            }
        }
        Cards(choices: choices, chosen: Set(effects.map(\.0))) {
            pictures.samples["effects \($0) \(clip.media)"]
        } choose: { kind in
            let others = effects.filter { $0.0 != kind }
            set(others.count < effects.count ? others : effects + [(kind, 0.5)])
        }
        .task(id: "\(clip.media) \(choices.count)") { pictures.readSamples("effects", choices.map(\.value), on: clip.media) }
    }
}

struct AnimationsPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        part("In", "enter", "animations", 0.5)
        part("Out", "exit", "animations", 0.5)
        part("Loop", "repeat", "loops", 2)
    }

    @ViewBuilder private func part(_ label: LocalizedStringKey, _ field: String, _ list: String, _ length: Double) -> some View {
        let now = clip.json["animations"][field]
        let none = [Choice(value: "", label: String(localized: "None"))]
        Heading(label)
        Chips(none + editor.catalog.choices(list), now["kind"].string("")) { kind in
            let value: Any = kind.isEmpty ? NSNull() : ["kind": kind, "duration": now["duration"].double(length)] as [String: Any]
            editor.edit("set_animations", ["id": clip.id, "animations": [field: value]])
        }
        if let kind = now["kind"].string {
            LiveSlider(
                label: "Length", value: now["duration"].double(length), range: editor.catalog.limits("animation", 0.1...5),
                resting: length, format: LiveSlider.seconds
            ) {
                editor.edit("set_animations", ["id": clip.id, "animations": [field: ["kind": kind, "duration": $0] as [String: Any]]], live: $1)
            } done: {
                editor.endLive()
            }
        }
    }
}

/// Into the clip after this one.
struct TransitionPanel: View {
    @ObservedObject var editor: Editor
    @ObservedObject var pictures: Pictures
    let clip: Clip

    var body: some View {
        let choices = editor.catalog.choices("transitions")
        let length = clip.json["transition"]["duration"].double(0.6)
        if clip.id == editor.timeline.main.last?.id || !editor.timeline.isOnMain(clip) {
            Hint("Transitions go between two clips of the main track.")
        } else {
            if let kind = clip.transition {
                LiveSlider(
                    label: "Length", value: length, range: editor.catalog.limits("transition", 0.1...3), format: LiveSlider.seconds
                ) {
                    editor.edit("transition", ["id": clip.id, "kind": kind, "duration": $0], live: $1)
                } done: {
                    editor.endLive()
                }
                HStack {
                    Button("Remove") { editor.edit("transition", ["id": clip.id, "kind": "none"]) }
                    Button("Apply to all") { editor.edit("transition_to_all", ["kind": kind, "duration": length]) }
                }
                .buttonStyle(FilledButton(isMain: false))
            }
            Cards(choices: choices, chosen: Set([clip.transition].compactMap { $0 })) {
                pictures.samples["transitions \($0) \(clip.media)"]
            } choose: {
                editor.edit("transition", ["id": clip.id, "kind": $0, "duration": length])
                editor.seek(max(clip.end - 1, clip.start))
                editor.play()
            }
            .task(id: "\(clip.media) \(choices.count)") {
                pictures.readSamples("transitions", choices.map(\.value), on: clip.media)
            }
        }
    }
}

struct TransformPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        if editor.timeline.isOnMain(clip) {
            Chips([(false, String(localized: "Fit")), (true, String(localized: "Fill the frame"))], clip.json["fill"].isOn) {
                editor.edit("fit", ["id": clip.id, "fill": $0, "together": true])
            }
        } else {
            LiveSlider(
                label: "Size", value: clip.json["scale"].double(1), range: editor.catalog.limits("overlay_scale", 0.1...1), resting: 1
            ) {
                editor.edit("set_overlay", ["id": clip.id, "scale": $0], live: $1)
            } done: {
                editor.endLive()
            }
        }
        LookSlider(
            editor: editor, clip: clip, label: "Zoom", path: "zoom", range: 0.1...5, resting: 1, property: "Zoom")
        LookSlider(
            editor: editor, clip: clip, label: "Rotation", path: "rotation", range: -180...180, format: LiveSlider.degrees,
            property: "Rotation")
        LookSlider(editor: editor, clip: clip, label: "Opacity", path: "opacity", range: 0...1, resting: 1, property: "Opacity")
        HStack {
            Button("Flip sideways") { editor.look(clip, "flip_h", !clip.look["flip_h"].isOn) }
            Button("Flip upside down") { editor.look(clip, "flip_v", !clip.look["flip_v"].isOn) }
        }
        .buttonStyle(FilledButton(isMain: false))
        Heading("Crop")
        ForEach([("Left", "left"), ("Right", "right"), ("Top", "top"), ("Bottom", "bottom")], id: \.1) { label, side in
            LookSlider(editor: editor, clip: clip, label: LocalizedStringKey(label), path: "crop.\(side)", range: 0...0.9)
        }
        Hint("On the picture: drag to move, two fingers to size and turn.")
    }
}

struct BackgroundPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        let now = clip.json["background"]
        let kind = now["Color"].isThere ? "Color" : now["Blur"].isThere ? "Blur" : "Black"
        let choices = [
            ("Black", String(localized: "Black")), ("Blur", String(localized: "Blurred")), ("Color", String(localized: "Color")),
        ]
        Hint("What shows around a video that doesn't fill the frame.")
        Chips(choices, kind) { set($0 == "Black" ? "Black" : $0 == "Blur" ? ["Blur": 0.5] : ["Color": 0xFFFFFF]) }
        if let blur = now["Blur"].double {
            LiveSlider(label: "Blur", value: blur, range: 0...1) { set(["Blur": $0], live: $1) } done: { editor.endLive() }
        }
        if let color = now["Color"].int { ColorRow(label: "Color", rgb: color) { set(["Color": $0]) } }
        Button("Apply to all clips") { editor.edit("background_to_all", ["id": clip.id]) }.buttonStyle(FilledButton(isMain: false))
    }

    private func set(_ background: Any, live: Bool = false) {
        editor.edit("set_background", ["id": clip.id, "background": background], live: live)
    }
}

struct BlendPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        Chips(editor.catalog.choices("blend_modes"), clip.look["blend"].string("Normal")) { editor.look(clip, "blend", $0) }
        LookSlider(editor: editor, clip: clip, label: "Opacity", path: "opacity", range: 0...1, resting: 1, property: "Opacity")
        Hint("How an overlay mixes with what is below it.")
    }
}

struct MaskPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        let mask = clip.look["mask"]
        let none = [Choice(value: "", label: String(localized: "None"))]
        Chips(none + editor.catalog.choices("masks"), mask.isThere ? mask["shape"].string("Circle") : "") {
            editor.look(clip, "mask", $0.isEmpty ? nil : ["shape": $0])
        }
        if mask.isThere {
            point("Across", "center", mask, 0, 0.5, 0...1)
            point("Down", "center", mask, 1, 0.5, 0...1)
            point("Width", "size", mask, 0, 0.6, 0.02...2)
            point("Height", "size", mask, 1, 0.6, 0.02...2)
            LookSlider(
                editor: editor, clip: clip, label: "Rotation", path: "mask.rotation", range: -180...180, format: LiveSlider.degrees)
            LookSlider(editor: editor, clip: clip, label: "Soft edge", path: "mask.feather", range: 0...1)
            LookSlider(editor: editor, clip: clip, label: "Round corners", path: "mask.corner", range: 0...1)
            Toggle("Invert", isOn: Binding(get: { mask["invert"].isOn }, set: { editor.look(clip, "mask.invert", $0) }))
        }
    }

    private func point(
        _ label: LocalizedStringKey, _ field: String, _ mask: JSON, _ part: Int, _ resting: Double, _ range: ClosedRange<Double>
    ) -> some View {
        let now = mask[field].pair ?? CGPoint(x: resting, y: resting)
        return LiveSlider(label: label, value: part == 0 ? now.x : now.y, range: range, resting: resting) {
            editor.look(clip, "mask.\(field)", part == 0 ? [$0, now.y] : [now.x, $0], live: $1)
        } done: {
            editor.endLive()
        }
    }
}

struct ChromaPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        let key = clip.look["key"]
        let none = [Choice(value: "", label: String(localized: "None"))]
        Hint("Makes a green or blue background see-through.")
        Chips(none + editor.catalog.choices("key_colors"), key["color"].string("")) {
            editor.look(clip, "key", $0.isEmpty ? nil : ["color": $0, "strength": key["strength"].double(0.5)] as [String: Any])
        }
        if key.isThere { LookSlider(editor: editor, clip: clip, label: "Strength", path: "key.strength", range: 0...1, resting: 0.5) }
    }
}

struct CutoutPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        let cutout = clip.look["cutout"]
        Toggle("Remove background", isOn: Binding(get: { cutout.isThere }, set: { on in
            editor.look(clip, "cutout", on ? [String: Any]() : nil)
        }))
        Hint("People stay and the rest becomes see-through. It is done on this device.")
        if cutout.isThere {
            ForEach(editor.catalog.choices("cutout_qualities")) { choice in
                ModelRow(
                    choice: choice, isChosen: cutout["quality"].string == choice.value, job: editor.jobs["cutout_model"],
                    choose: { editor.look(clip, "cutout.quality", choice.value) },
                    download: { editor.start("download_cutout_model", ["quality": choice.value]) },
                    cancel: { editor.cancel("cutout_model") })
            }
            if cutout["quality"].string == "Fine" { Hint("The preview uses the fast one: the exported video is finer, and takes much longer.") }
            LookSlider(editor: editor, clip: clip, label: "Edge", path: "cutout.edge")
            LookSlider(editor: editor, clip: clip, label: "Soft edge", path: "cutout.softness", range: 0...1, resting: 0.3)
        }
    }
}

struct KeyframesPanel: View {
    @ObservedObject var editor: Editor
    let clip: Clip

    var body: some View {
        let times = clip.keyframeTimes.map { clip.start + $0 }
        let isHere = clip.hasKeyframe(at: editor.playhead)
        Hint("Pin how the clip is now, go to another moment and change it: Gume moves between them.")
        HStack {
            IconButton("chevron.left", "Previous keyframe") { if let time = times.last(where: { $0 < editor.playhead - 0.02 }) { editor.seek(time) } }
            Button {
                editor.edit(isHere ? "remove_keyframe" : "add_keyframe", ["id": clip.id, "at": editor.playhead])
            } label: {
                Label(isHere ? "Remove keyframe" : "Add keyframe", systemImage: isHere ? "diamond.fill" : "diamond")
            }
            .buttonStyle(FilledButton(isMain: !isHere))
            IconButton("chevron.right", "Next keyframe") { if let time = times.first(where: { $0 > editor.playhead + 0.02 }) { editor.seek(time) } }
        }
        if isHere {
            Heading("Way to the next one")
            Chips(editor.catalog.choices("easings"), easing) {
                editor.edit("set_easing", ["id": clip.id, "at": editor.playhead, "easing": $0])
            }
        }
        if !times.isEmpty {
            Button("Remove all keyframes") { editor.edit("clear_keyframes", ["id": clip.id]) }.buttonStyle(FilledButton(isMain: false))
        }
    }

    private var easing: String? {
        for (_, keys) in clip.json["keyframes"].object {
            let key = JSON(keys).list.first { abs(clip.start + $0["time"].double(0) - editor.playhead) < 0.01 }
            if let key { return key["easing"].string("Linear") }
        }
        return nil
    }
}
