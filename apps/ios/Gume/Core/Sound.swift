import AVFoundation

/// Plays what is heard from a moment on. It ends by itself, or with `stop`.
final class SoundPlayer: @unchecked Sendable {
    static let rate = 48_000
    private let output = AVAudioEngine()
    private let player = AVAudioPlayerNode()
    private let lock = NSLock()
    private var isStopped = false
    private var hasStarted = false

    /// The picture waits for this, so both go together.
    var isHeard: Bool { lock.withLock { hasStarted } }

    init(_ engine: Engine, from time: Double, isMuted: Bool = false) {
        Thread.detachNewThread { [self] in
            Thread.current.name = "sound"
            Thread.current.qualityOfService = .userInteractive
            play(engine.sound(from: time, rate: Self.rate), isMuted: isMuted)
        }
    }

    /// Silence at once; the thread ends by itself.
    func stop() {
        lock.withLock { isStopped = true }
        player.volume = 0
    }

    private var goesOn: Bool { lock.withLock { !isStopped } }

    private func play(_ sound: Engine.Sound, isMuted: Bool) {
        guard let format = AVAudioFormat(standardFormatWithSampleRate: Double(Self.rate), channels: 2) else { return }
        output.attach(player)
        output.connect(player, to: output.mainMixerNode, format: format)
        output.mainMixerNode.outputVolume = isMuted ? 0 : 1
        guard (try? output.start()) != nil else { return }
        // A few chunks ahead are enough, and an edit is heard sooner.
        // Made with none and given its places after: the system ends the app when
        // one goes away with fewer than it was made with, as at the end here.
        let room = DispatchSemaphore(value: 0)
        for _ in 0..<6 { room.signal() }
        var waiting = 0
        while goesOn, let chunk = sound.next() {
            let count = chunk.count / 2
            guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count)),
                let sides = buffer.floatChannelData
            else { break }
            buffer.frameLength = AVAudioFrameCount(count)
            for index in 0..<count {
                sides[0][index] = chunk[index * 2]
                sides[1][index] = chunk[index * 2 + 1]
            }
            while room.wait(timeout: .now() + 0.1) == .timedOut { if !goesOn { return finish() } }
            waiting += 1
            player.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { _ in room.signal() }
            if waiting == 1 {
                player.play()
                lock.withLock { hasStarted = true }
            }
        }
        // Lets the last ones be heard.
        for _ in 0..<min(waiting, 6) {
            while goesOn, room.wait(timeout: .now() + 0.1) == .timedOut {}
        }
        finish()
    }

    private func finish() {
        player.stop()
        output.stop()
    }
}

/// Records the microphone into a file of the engine's. Ask for the
/// permission first.
final class VoiceRecorder: @unchecked Sendable {
    private let input = AVAudioEngine()
    private let recording: Engine.Recording
    private let writing = DispatchQueue(label: "voice-over")
    private var count = 0
    private var level: Float = 0
    private let rate: Double

    /// `onProgress` hears of seconds and level, on any thread; `onFull` when
    /// the disk is.
    init?(onProgress: @escaping (Double, Float) -> Void, onFull: @escaping () -> Void) {
        let format = input.inputNode.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0,
            let recording = Engine.Recording(rate: Int(format.sampleRate))
        else { return nil }
        self.recording = recording
        rate = format.sampleRate
        input.inputNode.installTap(onBus: 0, bufferSize: 2400, format: format) { [weak self] buffer, _ in
            guard let self, let samples = buffer.floatChannelData?[0] else { return }
            let chunk = [Float](UnsafeBufferPointer(start: samples, count: Int(buffer.frameLength)))
            self.writing.async {
                guard self.recording.write(chunk, count: chunk.count) else { return onFull() }
                self.count += chunk.count
                // Up at once, down slowly, to be readable.
                self.level = max(min(chunk.reduce(0) { max($0, abs($1)) }, 1), self.level * 0.8)
                onProgress(Double(self.count) / self.rate, self.level)
            }
        }
        do { try input.start() } catch { return nil }
    }

    var seconds: Double { writing.sync { Double(count) / rate } }

    /// The file's path, when it is kept.
    func finish(keep: Bool) -> String? {
        input.inputNode.removeTap(onBus: 0)
        input.stop()
        return writing.sync { recording.finish(keep: keep) }
    }
}
