import CoreGraphics
import Foundation

/// The timeline as the engine tells it (PROTOCOL.md, "State").
struct Timeline {
    var revision = -1
    var edits = 0
    var duration = 0.0
    var size = CGSize(width: 1920, height: 1080)
    var frameRate = 30.0
    var aspect = "Original"
    var masterVolume = 1.0
    var canUndo = false
    var canRedo = false
    var canPaste = false
    var dirty = false
    var selected: Int?
    var selection: Set<Int> = []
    var mainTrack = Track(JSON(nil))
    var main: [Clip] = []
    /// Bottom first.
    var lanes: [Track] = []
    var captions: [Item] = []
    var texts: [Item] = []
    var media: [Media] = []

    init() {}

    init(_ state: JSON) {
        revision = state["revision"].int ?? 0
        edits = state["edits"].int ?? 0
        duration = state["duration"].double(0)
        if let size = state["size"].pair { self.size = CGSize(width: size.x, height: size.y) }
        frameRate = state["frame_rate"].double(30)
        aspect = state["aspect"].string("Original")
        masterVolume = state["master_volume"].double(1)
        canUndo = state["can_undo"].isOn
        canRedo = state["can_redo"].isOn
        canPaste = state["can_paste"].isOn
        dirty = state["dirty"].isOn
        selected = state["selected"].int
        selection = Set(state["selection"].list.compactMap(\.int))
        mainTrack = Track(state["main_track"])
        main = state["main"].list.map(Clip.init)
        lanes = state["lanes"].list.map(Track.init)
        captions = state["captions"].list.map { Item($0, kind: .caption) }
        texts = state["texts"].list.map { Item($0, kind: .text) }
        media = state["media"].list.map(Media.init)
    }

    var overlays: [Track] { lanes.filter { $0.kind == "overlay" } }
    var sounds: [Track] { lanes.filter { $0.kind == "audio" } }
    var allClips: [Clip] { main + lanes.flatMap(\.clips) }
    var selectedClip: Clip? { selected.flatMap { id in allClips.first { $0.id == id } } }
    var selectedItems: [Item] { (texts + captions).filter(\.isSelected) }
    var selectedItem: Item? { selectedItems.first }
    var hasSelection: Bool { selectedClip != nil || selectedItem != nil }

    func track(of clip: Clip) -> Track? { lanes.first { $0.clips.contains { $0.id == clip.id } } }
    func isOnMain(_ clip: Clip) -> Bool { main.contains { $0.id == clip.id } }
    func mainClip(at time: Double) -> Clip? {
        main.first { $0.start <= time && time < $0.end } ?? (time >= duration ? main.last : nil)
    }
    func media(_ id: Int) -> Media? { media.first { $0.id == id } }
}

struct Track: Identifiable {
    let id: Int
    let kind: String
    let name: String
    let isHidden: Bool
    let isMuted: Bool
    let isLocked: Bool
    let ducks: Bool
    let volume: Double
    let clips: [Clip]

    init(_ track: JSON) {
        id = track["id"].int ?? 0
        kind = track["kind"].string("main")
        name = track["name"].string("")
        isHidden = track["hidden"].isOn
        isMuted = track["muted"].isOn
        isLocked = track["locked"].isOn
        ducks = track["duck"].isOn
        volume = track["volume"].double(1)
        clips = track["clips"].list.map(Clip.init)
    }
}

struct Clip: Identifiable {
    /// All the engine says of it: panels read `look`, `sound`… by path.
    let json: JSON
    let id: Int
    let media: Int
    let name: String
    let start: Double
    let duration: Double
    let sourceStart: Double
    let speed: Double
    let hasVideo: Bool
    let hasAudio: Bool
    let isHeld: Bool
    let isReversed: Bool

    init(_ clip: JSON) {
        json = clip
        id = clip["id"].int ?? 0
        media = clip["media"].int ?? 0
        name = clip["name"].string("")
        start = clip["start"].double(0)
        duration = clip["duration"].double(0)
        sourceStart = clip["source_start"].double(0)
        speed = clip["speed"].double(1)
        hasVideo = clip["has_video"].isOn
        hasAudio = clip["has_audio"].isOn
        isHeld = clip["held"].isOn
        isReversed = clip["reversed"].isOn
    }

    var end: Double { start + duration }
    var look: JSON { json["look"] }
    var sound: JSON { json["sound"] }
    var transition: String? { json["transition"]["kind"].string }
    var keyframeTimes: [Double] { json["keyframe_times"].list.compactMap(\.double) }
    var beats: [Double] { json["beats"].list.compactMap(\.double) }

    /// Seconds into its file at `time` of the timeline.
    func source(at time: Double) -> Double {
        let into = (time - start) * speed
        return sourceStart + (isReversed ? duration * speed - into : into)
    }

    /// A property as it is at `time`, keyframes included; `Zoom`, `Offset`…
    func value(_ property: String, at time: Double) -> CGPoint {
        let keys = json["keyframes"][property.lowercased()].list
        let resting = property == "Volume" ? json["volume"] : look[property.lowercased()]
        let fallback = ["Zoom", "Opacity", "Volume"].contains(property) ? 1.0 : 0.0
        func point(_ value: JSON) -> CGPoint { value.pair ?? CGPoint(x: value.double(fallback), y: 0) }
        guard let first = keys.first, let last = keys.last else { return point(resting) }
        let at = time - start
        guard at > first["time"].double(0) else { return point(first["value"]) }
        guard at < last["time"].double(0) else { return point(last["value"]) }
        let next = keys.firstIndex { $0["time"].double(0) > at } ?? keys.count - 1
        let (before, after) = (keys[next - 1], keys[next])
        let (from, to) = (point(before["value"]), point(after["value"]))
        let length = after["time"].double(0) - before["time"].double(0)
        let along = ease(before["easing"].string("Linear"), (at - before["time"].double(0)) / max(length, 1e-9))
        return CGPoint(x: from.x + (to.x - from.x) * along, y: from.y + (to.y - from.y) * along)
    }

    func hasKeyframe(at time: Double) -> Bool { keyframeTimes.contains { abs(start + $0 - time) < 0.01 } }
}

private func ease(_ easing: String, _ t: Double) -> Double {
    switch easing {
    case "EaseIn": return t * t
    case "EaseOut": return t * (2 - t)
    case "EaseBoth": return t * t * (3 - 2 * t)
    default: return t
    }
}

/// A text, a shape or a caption.
struct Item: Identifiable {
    enum Kind: String { case caption, text }

    let kind: Kind
    let json: JSON
    let id: Int
    let start: Double
    let end: Double
    let text: String
    let title: String
    let isSelected: Bool
    let anchor: CGPoint?

    init(_ item: JSON, kind: Kind) {
        self.kind = kind
        json = item
        id = item["id"].int ?? 0
        start = item["start"].double(0)
        end = item["end"].double(0)
        text = item["text"].string("")
        title = item["title"].string("")
        isSelected = item["selected"].isOn
        anchor = item["anchor"].pair
    }

    var style: JSON { json["style"] }
    var shape: JSON { json["shape"] }
}

struct Media: Identifiable {
    let id: Int
    let name: String
    let duration: Double
    let hasVideo: Bool
    let hasAudio: Bool
    let isStill: Bool
    let isMissing: Bool
    let isUsed: Bool

    init(_ media: JSON) {
        id = media["id"].int ?? 0
        name = media["name"].string("")
        duration = media["duration"].double(0)
        hasVideo = media["has_video"].isOn
        hasAudio = media["has_audio"].isOn
        isStill = media["still"].isOn
        isMissing = media["missing"].isOn
        isUsed = media["used"].isOn
    }
}

/// One of the engine's choices, named in the person's language.
struct Choice: Identifiable, Hashable {
    let value: String
    let label: String
    var megabytes = 0
    var isDownloaded = true
    var id: String { value }
}

/// Every choice the engine offers.
struct Catalog {
    private let json: JSON

    init(_ json: JSON = JSON(nil)) { self.json = json }

    func choices(_ list: String) -> [Choice] {
        json[list].list.map { choice in
            let value = choice["value"].string("")
            return Choice(
                value: value, label: Words.label("\(list).\(value)") ?? choice["label"].string(value),
                megabytes: choice["megabytes"].int ?? 0, isDownloaded: choice["downloaded"].raw == nil || choice["downloaded"].isOn)
        }
    }

    func numbers(_ list: String) -> [Int] { json[list].list.compactMap(\.int) }

    func limits(_ name: String, _ fallback: ClosedRange<Double>) -> ClosedRange<Double> {
        guard let limits = json["limits"][name].pair, limits.x < limits.y else { return fallback }
        return limits.x...limits.y
    }
}

/// What the engine says, translated (`tools/words.py` takes it from the
/// Android app).
enum Words {
    private static let all: [String: String] = {
        let language = Bundle.main.preferredLocalizations.first?.hasPrefix("pt") == true ? "pt" : "en"
        guard let file = Bundle.main.url(forResource: "engine-words", withExtension: "json"),
            let data = try? Data(contentsOf: file)
        else { return [:] }
        return JSON(parsing: data)[language].object as? [String: String] ?? [:]
    }()

    static func label(_ key: String) -> String? { all[key] }

    /// Why something didn't work, or nil when the person stopped it.
    static func error(_ code: String, _ text: String) -> String? {
        if code == "cancelled" { return nil }
        if let known = all["error.\(code)"], code != "other" { return known }
        return (all["error.other"] ?? "%s").replacingOccurrences(of: "%s", with: text)
    }
}
