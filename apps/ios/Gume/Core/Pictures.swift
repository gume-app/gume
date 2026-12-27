import SwiftUI

/// Seen from every thread; a moment late does no harm.
final class Flag: @unchecked Sendable { var isOn = false }

/// Pictures and sound shapes for the timeline and the cards, read in the
/// background and kept while there is memory.
@MainActor
final class Pictures: ObservableObject {
    struct Strip {
        var step = 1.0
        var images: [Int: CGImage] = [:]

        /// The nearest at or before `time`, seconds into the file.
        func image(at time: Double) -> CGImage? {
            var index = max(Int(time / step), 0)
            while index > 0, images[index] == nil { index -= 1 }
            return images[index]
        }
    }

    @Published private(set) var strips: [Int: Strip] = [:]
    @Published private(set) var waves: [Int: [Float]] = [:]
    @Published private(set) var thumbnails: [Int: CGImage] = [:]
    @Published private(set) var samples: [String: CGImage] = [:]

    private let engine: Engine
    private let reading = DispatchQueue(label: "pictures", qos: .utility)
    private var asked: Set<String> = []
    private let stopped = Flag()

    init(_ engine: Engine) { self.engine = engine }

    func stop() { stopped.isOn = true }

    private func once(_ key: String, _ work: @escaping () -> Void) {
        guard asked.insert(key).inserted else { return }
        reading.async { [stopped] in if !stopped.isOn { work() } }
    }

    func readStrip(of media: Int) {
        once("strip \(media)") { [engine, stopped] in
            var fresh: [Int: CGImage] = [:]
            engine.filmstrip(of: media, height: 96) { step in
                Task { @MainActor in self.strips[media] = Strip(step: step) }
            } found: { index, image in
                fresh[index] = image
                // Not each one by itself: every change draws the timeline.
                if fresh.count >= 8 || index == 0 {
                    let some = fresh
                    fresh = [:]
                    Task { @MainActor in self.strips[media]?.images.merge(some) { $1 } }
                }
                return !stopped.isOn
            }
            let rest = fresh
            Task { @MainActor in self.strips[media]?.images.merge(rest) { $1 } }
        }
    }

    func readWave(of media: Int) {
        once("wave \(media)") { [engine] in
            let wave = engine.waveform(of: media)
            Task { @MainActor in self.waves[media] = wave }
        }
    }

    func readThumbnail(of media: Int) {
        once("thumbnail \(media)") { [engine] in
            let image = picture(engine.thumbnail(of: media, width: 240, height: 240))
            Task { @MainActor in self.thumbnails[media] = image }
        }
    }

    /// The cards of "filters", "effects" or "transitions", on the person's own clip.
    func readSamples(_ list: String, _ values: [String], on media: Int) {
        once("samples \(list) \(media)") { [engine, stopped] in
            let from = engine.thumbnail(of: media, width: 144, height: 144)
            for value in values where !stopped.isOn {
                let image = Engine.sample(list, value, from: from)
                Task { @MainActor in self.samples["\(list) \(value) \(media)"] = image }
            }
        }
    }

    /// The cards of "text_looks" and "caption_templates".
    func readTexts(_ list: String, _ values: [String]) {
        once("texts \(list)") { [stopped] in
            let field = list == "text_looks" ? "look" : "template"
            let text = String(localized: "Your text")
            for value in values where !stopped.isOn {
                let image = Engine.textPicture(["text": text, field: value], width: 240, height: 135)
                Task { @MainActor in self.samples["\(list) \(value)"] = image }
            }
        }
    }

    /// Memory is short: what can be read again goes.
    func forget() {
        strips = [:]
        thumbnails = [:]
        samples = [:]
        asked = []
    }
}
