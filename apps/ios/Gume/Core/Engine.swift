import CoreGraphics
import Foundation
import GumeEngine

/// The Rust engine (`apps/ios/rust`). `Editor` is its user, with `Pictures`
/// and the sound behind it. Every call may take a while: off the main thread.
final class Engine: @unchecked Sendable {
    /// The engine locks what it needs to, so calls may come from any thread.
    private let edit: UnsafeMutableRawPointer

    static func start(dataFolder: URL, version: String) { gume_init(dataFolder.path, version) }

    init() { edit = gume_create() }

    deinit { gume_destroy(edit) }

    /// Runs a command of apps/android/PROTOCOL.md.
    func command(_ op: String, _ fields: [String: Any] = [:]) -> JSON {
        var command = fields
        command["op"] = op
        guard let data = try? JSONSerialization.data(withJSONObject: command),
            let text = String(data: data, encoding: .utf8)
        else { return JSON(["error": "not a command", "code": "other"]) }
        return JSON(parsing: take(gume_command(edit, text)))
    }

    /// With `soon` a finger that goes back doesn't wait for the very picture,
    /// but gets the nearest there is: `settle` tells when to ask again.
    func frame(at time: Double, width: Int, height: Int, playing: Bool, soon: Bool = false) -> CGImage? {
        picture(take(gume_render_frame(edit, time, UInt32(width), UInt32(height), playing, soon)), isOpaque: true)
    }

    /// Gets ready for the next moment until one `isWanted`. True when there is
    /// a better picture of the last one.
    func settle(until isWanted: () -> Bool) -> Bool {
        while !isWanted() {
            switch gume_settle_frame(edit) {
            case 0: return false
            case 2: return true
            default: break
            }
        }
        return false
    }

    /// As the engine gave it, for `sample`.
    func thumbnail(of media: Int, width: Int, height: Int) -> Data {
        take(gume_thumbnail(edit, UInt64(media), UInt32(width), UInt32(height)))
    }

    /// 50 peaks a second, 0 to 1.
    func waveform(of media: Int) -> [Float] { floats(gume_waveform(edit, UInt64(media))) }

    /// A filter, effect or transition shown on what `thumbnail` gave.
    static func sample(_ list: String, _ value: String, from: Data, to: Data = Data()) -> CGImage? {
        let bytes = from.withUnsafeBytes { from in
            to.withUnsafeBytes { to in
                gume_sample(
                    list, value, from.bindMemory(to: UInt8.self).baseAddress, from.count,
                    to.bindMemory(to: UInt8.self).baseAddress, to.count)
            }
        }
        return picture(take(bytes))
    }

    /// `{"text", "look" or "template" or "style"}`.
    static func textPicture(_ request: [String: Any], width: Int, height: Int) -> CGImage? {
        guard let data = try? JSONSerialization.data(withJSONObject: request),
            let text = String(data: data, encoding: .utf8)
        else { return nil }
        return picture(take(gume_text_picture(text, UInt32(width), UInt32(height))))
    }

    /// Reads pictures along a video until there are no more or `found` says
    /// false. Tells first how many seconds are between them.
    func filmstrip(of media: Int, height: Int, step: (Double) -> Void, found: (Int, CGImage) -> Bool) {
        var seconds = 0.0
        guard let strip = gume_filmstrip_start(edit, UInt64(media), UInt32(height), &seconds) else { return }
        defer { gume_filmstrip_stop(strip) }
        step(seconds)
        while true {
            let bytes = take(gume_filmstrip_next(strip))
            guard bytes.count > 12, let image = picture(bytes, after: 4) else { return }
            if !found(Int(number(bytes, at: 0)), image) { return }
        }
    }

    /// What is heard from `time` on, for one thread.
    func sound(from time: Double, rate: Int) -> Sound { Sound(gume_audio_start(edit, time, UInt32(rate))) }

    final class Sound: @unchecked Sendable {
        private let audio: UnsafeMutableRawPointer?

        fileprivate init(_ audio: UnsafeMutableRawPointer?) { self.audio = audio }

        deinit { if let audio { gume_audio_stop(audio) } }

        /// Left and right in turn; nil at the end.
        func next() -> [Float]? {
            guard let audio else { return nil }
            let chunk = floats(gume_audio_next(audio))
            return chunk.isEmpty ? nil : chunk
        }
    }

    /// A voice-over being written, by one thread.
    final class Recording: @unchecked Sendable {
        private var file: UnsafeMutableRawPointer?

        init?(rate: Int) {
            file = gume_record_start(UInt32(rate), 1)
            if file == nil { return nil }
        }

        deinit { _ = finish(keep: false) }

        /// False when the disk is full.
        func write(_ samples: UnsafePointer<Float>, count: Int) -> Bool {
            guard let file else { return false }
            return gume_record_write(file, samples, count)
        }

        /// Its path, when something was recorded and is kept.
        func finish(keep: Bool) -> String? {
            guard let file else { return nil }
            self.file = nil
            let path = String(data: take(gume_record_stop(file, keep)), encoding: .utf8)
            return path?.isEmpty == false ? path : nil
        }
    }
}

/// The engine's bytes, given back to it when Swift is done.
private func take(_ bytes: GumeBytes) -> Data {
    guard let data = bytes.data else { return Data() }
    return Data(bytesNoCopy: data, count: bytes.length, deallocator: .custom { _, _ in gume_free(bytes) })
}

private func floats(_ bytes: GumeBytes) -> [Float] {
    take(bytes).withUnsafeBytes { raw in
        [Float](unsafeUninitializedCapacity: raw.count / 4) { buffer, count in
            count = raw.count / 4
            UnsafeMutableRawBufferPointer(buffer).copyBytes(from: raw.prefix(count * 4))
        }
    }
}

private func number(_ bytes: Data, at place: Int) -> UInt32 {
    bytes.withUnsafeBytes { UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: place, as: UInt32.self)) }
}

/// Width, height and RGBA, after `skipped` bytes. The pixels aren't copied.
func picture(_ bytes: Data, after skipped: Int = 0, isOpaque: Bool = false) -> CGImage? {
    guard bytes.count > skipped + 8 else { return nil }
    let (width, height) = (Int(number(bytes, at: skipped)), Int(number(bytes, at: skipped + 4)))
    guard width > 0, height > 0, bytes.count >= skipped + 8 + width * height * 4 else { return nil }
    let start = bytes.startIndex + skipped + 8
    guard let provider = CGDataProvider(data: bytes[start...] as CFData) else { return nil }
    return CGImage(
        width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGBitmapInfo(rawValue: (isOpaque ? CGImageAlphaInfo.noneSkipLast : .last).rawValue),
        provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
}
