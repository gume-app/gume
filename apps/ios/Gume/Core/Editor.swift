import AVFoundation
import SwiftUI

/// Where a picked file goes.
enum Target: String { case main, insert, overlay, audio, library }

/// An open edit: the only one that talks to the engine. Views call it and
/// read what it publishes; it does the work on threads of its own.
@MainActor
final class Editor: ObservableObject {
    @Published private(set) var timeline = Timeline()
    @Published private(set) var catalog = Catalog()
    @Published private(set) var jobs = JSON(nil)
    @Published private(set) var preview: CGImage?
    /// What is on that picture and where, lowest first; for touch.
    @Published private(set) var boxes: [Box] = []
    @Published private(set) var playhead = 0.0
    @Published private(set) var isPlaying = false
    @Published private(set) var importing = 0
    @Published private(set) var voice: Voice?
    @Published private(set) var isOpen = false
    /// For a short notice; already translated.
    @Published var message: String?
    @Published var exported: Exported?
    /// Exported, and on its way to Photos, which may be asking the person first.
    @Published private(set) var isSaving = false

    enum Exported { case saved(URL), notSaved(URL, isAllowed: Bool), failed(String) }

    struct Voice { var seconds: Double; var level: Float }

    struct Box: Identifiable {
        enum Kind { case clip, text, caption }
        let kind: Kind
        let id: Int
        let center: CGPoint
        let size: CGSize
        let rotation: Double
    }

    let pictures: Pictures
    let file: URL
    private let engine = Engine()
    /// Commands go one after the other; frames and pictures beside them.
    private let commands = DispatchQueue(label: "commands", qos: .userInitiated)
    private let frames = DispatchQueue(label: "frames", qos: .userInteractive)

    init(_ file: URL) {
        self.file = file
        pictures = Pictures(engine)
        Task { await start() }
    }

    private func start() async {
        // Reads the fonts and tries the encoders: a moment, and nothing waits for it.
        Task { [engine] in catalog = Catalog(await background { engine.command("catalog") }) }
        if FileManager.default.fileExists(atPath: file.path) {
            await run("open", ["path": file.path])
            let missing = timeline.media.filter(\.isMissing).count
            if missing > 0 { message = String(localized: "\(missing) files of this project are missing") }
        } else {
            await run("state")
        }
        isOpen = true
        refresh()
        autosave()
    }

    /// Saves and lets go. The engine ends once nothing uses it.
    func close() async {
        pause()
        if voice != nil { stopVoice(keep: true) }
        pictures.stop()
        for job in ["export", "captions", "model", "cutout_model"] where jobs[job].isThere { cancel(job) }
        await save()
        isClosed = true
        _ = asked.next()
    }

    private var isClosed = false

    // MARK: Commands

    private func perform(_ op: String, _ fields: [String: Any]) async -> JSON {
        await withCheckedContinuation { done in
            commands.async { [engine] in done.resume(returning: engine.command(op, fields)) }
        }
    }

    private func background<T>(_ work: @escaping () -> T) async -> T {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async { done.resume(returning: work()) }
        }
    }

    /// Runs a command and takes the state it answers with; says so when it
    /// didn't work.
    @discardableResult
    func run(_ op: String, _ fields: [String: Any] = [:]) async -> JSON {
        let answer = await perform(op, fields)
        if let text = answer["error"].string {
            message = Words.error(answer["code"].string("other"), text)
            return answer
        }
        accept(answer)
        return answer
    }

    /// An older answer may come after a newer one.
    private func accept(_ state: JSON) {
        guard let revision = state["revision"].int, state["duration"].isThere, revision > timeline.revision else { return }
        let before = timeline.edits
        timeline = Timeline(state)
        if playhead > timeline.duration { playhead = timeline.duration }
        if timeline.edits != before { replaySoon() }
        refresh()
    }

    /// An edit, one step to undo. With `live` it is part of a drag: the total
    /// since the finger went down, and `endLive` when it is lifted.
    func edit(_ op: String, _ fields: [String: Any] = [:], live: Bool = false) {
        guard live else {
            sendLive()
            Task {
                await run(op, fields)
                await askJobs()
            }
            return
        }
        waiting = (op, fields)
        isMoving = true
        if !isSending { sendLive() }
    }

    private var drag = 0
    private var waiting: (String, [String: Any])?
    private var isSending = false

    /// The newest of a drag; those the engine was too slow for are skipped.
    private func sendLive() {
        guard let (op, fields) = waiting else { return }
        waiting = nil
        isSending = true
        let own: [String: Any] = ["coalesce": "drag \(drag)", "rebase": true]
        Task {
            await run(op, fields.merging(own) { $1 })
            isSending = false
            sendLive()
        }
    }

    func endLive() {
        sendLive()
        drag += 1
        isMoving = false
        Task {
            _ = await perform("end_drag", [:])
            refresh()
        }
    }

    // MARK: Playing

    func play() {
        guard !isPlaying, timeline.duration > 0 else { return }
        if playhead >= timeline.duration - 0.05 { playhead = 0 }
        isPlaying = true
        shown = (playhead, 0, 0)
        startSound()
        clock.start { [weak self] in self?.advance($0) }
    }

    func pause() {
        if voice != nil { return stopVoice(keep: true) }
        halt()
    }

    private func halt() {
        guard isPlaying else { return }
        isPlaying = false
        clock.stop()
        measure()
        replaying?.cancel()
        sound?.stop()
        sound = nil
        refresh()
    }

    func seek(_ time: Double) {
        guard voice == nil else { return }
        halt()
        playhead = min(max(time, 0), timeline.duration)
        refresh()
    }

    /// While a finger moves pictures are smaller, and come quicker.
    var isMoving = false {
        didSet {
            guard oldValue != isMoving else { return }
            if isMoving {
                moved = (playhead, CACurrentMediaTime(), 0, 0)
            } else {
                measureMove()
                refresh()
            }
        }
    }

    /// Where a drag was and when, pictures drawn since, and the longest one took.
    private var moved = (from: 0.0, at: 0.0, count: 0, slowest: 0.0)

    private let clock = Clock()
    private var sound: SoundPlayer?
    private var silence = 0.0
    private var replaying: Task<Void, Never>?

    private func advance(_ seconds: Double) {
        // The picture waits for the sound, so both start together.
        if let sound, !sound.isHeard, silence < 0.6 {
            silence += seconds
            return
        }
        if voice != nil, lead == nil { lead = recorder?.seconds }
        playhead = min(playhead + seconds, timeline.duration)
        // A voice may go on past the end.
        if playhead >= timeline.duration { halt() }
        refresh()
    }

    /// Where it started, pictures drawn, and the longest one took.
    private var shown = (from: 0.0, count: 0, slowest: 0.0)

    /// With GUME_MEASURE set, how smoothly it played, for the tests.
    private func measure() {
        guard ProcessInfo.processInfo.environment["GUME_MEASURE"] != nil else { return }
        note(String(
            format: "played %.2f s, drew %d pictures of %.0f, slowest %.0f ms\n", playhead - shown.from, shown.count,
            (playhead - shown.from) * timeline.frameRate, shown.slowest * 1000))
    }

    /// The same for a drag, which goes on when the finger is lifted fast.
    private func measureMove() {
        guard ProcessInfo.processInfo.environment["GUME_MEASURE"] != nil, moved.count > 0 else { return }
        let took = CACurrentMediaTime() - moved.at
        note(String(
            format: "moved %.2f s in %.2f s, drew %d pictures, %.0f a second, slowest %.0f ms\n", playhead - moved.from,
            took, moved.count, Double(moved.count) / took, moved.slowest * 1000))
    }

    private func note(_ line: String) {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("playback.txt")
        let before = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
        try? (before + line).write(to: file, atomically: true, encoding: .utf8)
    }

    private func startSound() {
        sound?.stop()
        silence = 0
        activateSound(recording: voice != nil)
        sound = SoundPlayer(engine, from: playhead, isMuted: voice != nil && isVoiceAlone)
    }

    /// Hears an edit made while playing, without stuttering in a drag.
    private func replaySoon() {
        replaying?.cancel()
        guard isPlaying else { return }
        replaying = Task {
            try? await Task.sleep(nanoseconds: 200_000_000)
            if !Task.isCancelled, isPlaying { startSound() }
        }
    }

    private func activateSound(recording: Bool) {
        let session = AVAudioSession.sharedInstance()
        let options: AVAudioSession.CategoryOptions = recording ? [.defaultToSpeaker, .allowBluetoothA2DP] : []
        try? session.setCategory(recording ? .playAndRecord : .playback, options: options)
        try? session.setActive(true)
    }

    // MARK: The picture

    /// Longest side of what is asked for; the view says how much it can show.
    var shownSide = 1080
    private var isDrawing = false
    private var isStale = false
    /// Up with every picture asked for: whoever gets ready for the next one stops.
    private let asked = Count()

    /// Draws the newest moment; those there was no time for are skipped.
    func refresh() {
        guard !isDrawing else { return isStale = true }
        guard isOpen, !isClosed else { return }
        isDrawing = true
        isStale = false
        let side = min(isPlaying ? 720 : isMoving ? 480 : 1080, max(shownSide, 240))
        let (time, isQuick, plays) = (playhead, isPlaying || isMoving, isPlaying && !isMoving)
        let needsBoxes = !isQuick || wantsBoxes
        let order = asked.next()
        frames.async { [engine, asked] in
            let start = CACurrentMediaTime()
            let image = engine.frame(at: time, width: side, height: side, playing: plays, soon: true)
            let took = CACurrentMediaTime() - start
            let boxes = !needsBoxes ? nil : engine.command("boxes", ["at": time])
            Task { @MainActor in
                self.preview = image
                if let boxes { self.boxes = Self.boxes(boxes) }
                self.isDrawing = false
                self.shown.count += 1
                self.shown.slowest = max(self.shown.slowest, took)
                if self.isMoving {
                    self.moved.count += 1
                    self.moved.slowest = max(self.moved.slowest, took)
                }
                if self.isStale { self.refresh() }
            }
            if engine.settle(until: { asked.now != order }) { Task { @MainActor in self.refresh() } }
        }
    }

    /// While something is dragged on the picture its frame goes along.
    var wantsBoxes = false

    private static func boxes(_ answer: JSON) -> [Box] {
        let kinds: [(String, Box.Kind)] = [("clips", .clip), ("captions", .caption), ("texts", .text)]
        return kinds.flatMap { list, kind in
            answer[list].list.map { box in
                Box(
                    kind: kind, id: box["id"].int ?? 0,
                    center: CGPoint(x: box["x"].double(0.5), y: box["y"].double(0.5)),
                    size: CGSize(width: box["width"].double(0), height: box["height"].double(0)),
                    rotation: box["rotation"].double(0))
            }
        }
    }

    // MARK: Selection and simple edits

    func select(_ clip: Clip) { edit("select", ["kind": "clip", "id": clip.id]) }
    func select(_ item: Item) { edit("select", ["kind": item.kind.rawValue, "id": item.id]) }
    func selectNone() { if timeline.hasSelection { edit("select", ["kind": "none"]) } }
    func split() { edit("split", ["at": playhead]) }
    func undo() { edit("undo") }
    func redo() { edit("redo") }

    /// The start or the end of what is selected comes to the playhead.
    func trim(_ edge: String) {
        Task {
            let result = await run("trim_to", ["edge": edge, "at": playhead])["result"]
            if let time = result["playhead"].double { seek(time) }
        }
    }

    /// Any part of a clip's look, by path: `look(clip, "color.fade", 0.3)`.
    func look(_ clip: Clip, _ path: String, _ value: Any?, live: Bool = false) {
        edit("set_look", ["id": clip.id, "look": patch(path, value), "at": playhead, "together": true], live: live)
    }

    func style(_ path: String, _ value: Any?, live: Bool = false) {
        edit("set_style", ["style": patch(path, value)], live: live)
    }

    func set(_ track: Track, _ fields: [String: Any], live: Bool = false) {
        edit("set_track", fields.merging(["track": track.id]) { $1 }, live: live)
    }

    // MARK: Files

    /// Adds files that are already in the app's folder, as one step.
    func add(_ files: [URL], to target: Target) async {
        guard !files.isEmpty else { return }
        while !isOpen { try? await Task.sleep(nanoseconds: 50_000_000) }
        let answer = await run("import", ["paths": files.map(\.path), "target": target.rawValue, "at": playhead])
        if answer["error"].isThere { return files.forEach(Files.discard) }
        let failed = answer["result"]["failed"].int ?? 0
        if failed > 0 { message = String(localized: "\(failed) files could not be read") }
        await save()
    }

    /// Copies files in, counting as importing while it does.
    func bring(_ count: Int, to target: Target, _ copy: @escaping (Int) async throws -> URL?) {
        importing += 1
        Task {
            var files: [URL] = []
            var failed = 0
            for index in 0..<count {
                do { if let file = try await copy(index) { files.append(file) } } catch { failed += 1 }
            }
            await add(files, to: target)
            if failed > 0 {
                message = Files.room < 100_000_000
                    ? String(localized: "There is no room left on this device")
                    : String(localized: "\(failed) files could not be read")
            }
            importing -= 1
        }
    }

    /// A file that was lost, found by the person.
    func relink(_ media: Media, to file: URL) {
        importing += 1
        Task {
            if let ours = try? await Task.detached(operation: { try Files.bring(file) }).value {
                let answer = await run("relink", ["media": media.id, "path": ours.path])
                if answer["error"].isThere { Files.discard(ours) } else { await save() }
            } else {
                message = String(localized: "\(1) files could not be read")
            }
            importing -= 1
        }
    }

    // MARK: Subtitle files

    func importSubtitles(_ file: URL) {
        Task {
            let isOurs = file.startAccessingSecurityScopedResource()
            await run("import_srt", ["path": file.path])
            if isOurs { file.stopAccessingSecurityScopedResource() }
        }
    }

    /// Written where exports go, to be shared from there.
    func exportSubtitles() async -> URL? {
        let file = Files.caches.appendingPathComponent(String(localized: "captions") + ".srt")
        return (await run("export_srt", ["path": file.path]))["error"].isThere ? nil : file
    }

    /// How many were changed.
    func replaceText(_ find: String, with: String, matchCase: Bool) async -> Int {
        (await run("replace_text", ["find": find, "with": with, "match_case": matchCase]))["result"]["count"].int ?? 0
    }

    func replace(_ clip: Clip, with file: URL) { edit("replace_media", ["id": clip.id, "path": file.path]) }

    @discardableResult
    func save() async -> Bool {
        // An edit that never had anything leaves no project behind.
        guard timeline.dirty, !(timeline.media.isEmpty && timeline.texts.isEmpty && !isSaved) else { return true }
        return !(await run("save", ["path": file.path]))["error"].isThere
    }

    var isNew: Bool { !isSaved }
    private var isSaved: Bool { FileManager.default.fileExists(atPath: file.path) }

    private func autosave() {
        Task { [weak self] in
            while true {
                try? await Task.sleep(nanoseconds: 20_000_000_000)
                guard let self, !self.isClosed else { return }
                if self.timeline.dirty, !self.isMoving { await self.save() }
            }
        }
    }

    // MARK: Jobs

    private var isAsking = false

    /// Follows what runs in the background until nothing does.
    private func askJobs() async {
        guard !isAsking else { return }
        isAsking = true
        defer { isAsking = false }
        while !isClosed {
            let now = await perform("jobs", [:])
            jobs = now
            if let revision = now["revision"].int, revision > timeline.revision { await run("state") }
            for note in now["notes"].list {
                if note["code"].string == "beats_found" { message = String(localized: "\(note["count"].int ?? 0) beats found") }
                if let error = note["error"].string { message = Words.error(note["code"].string("other"), error) }
            }
            await finish(now)
            guard now["busy"].isOn else { return }
            try? await Task.sleep(nanoseconds: 200_000_000)
        }
    }

    /// `"code: text"`.
    private static func why(_ job: JSON) -> String? {
        guard let error = job["error"].string else { return nil }
        let parts = error.components(separatedBy: ": ")
        return Words.error(parts[0], parts.dropFirst().joined(separator: ": "))
    }

    private func finish(_ now: JSON) async {
        for job in ["captions", "model", "cutout_model"] where now[job]["done"].isOn {
            if let why = Self.why(now[job]) { message = why }
            await clear(job)
            if job != "captions" { catalog = Catalog(await perform("catalog", [:])) }
        }
        let export = now["export"]
        guard export["done"].isOn else { return }
        // Before the job goes, so the panel never offers to export meanwhile.
        if let path = export["path"].string, export["error"].string == nil { isSaving = Self.isForPhotos(path) }
        await clear("export")
        guard export["error"].string == nil, let path = export["path"].string else {
            if let why = Self.why(export) { exported = .failed(why) }
            return
        }
        await publish(URL(fileURLWithPath: path))
    }

    private func clear(_ job: String) async {
        _ = await perform("clear", ["job": job])
        jobs = await perform("jobs", [:])
    }

    /// Starts what goes on in the background, and follows it.
    func start(_ job: String, _ options: [String: Any]) {
        Task {
            await run(job, options)
            await askJobs()
        }
    }

    func cancel(_ job: String) { commands.async { [engine] in _ = engine.command("cancel", ["job": job]) } }

    func export(_ options: [String: Any], extension kind: String) {
        halt()
        exported = nil
        let stamp = Date().formatted(.iso8601.year().month().day().time(includingFractionalSeconds: false))
        let name = "Gume \(stamp.replacingOccurrences(of: ":", with: "-")).\(kind)"
        start("export", options.merging(["path": Files.caches.appendingPathComponent(name).path]) { $1 })
    }

    func estimate(_ options: [String: Any]) async -> JSON { await perform("estimate", options) }

    private static func isForPhotos(_ path: String) -> Bool { !path.hasSuffix(".m4a") && !path.hasSuffix(".wav") }

    /// Sounds can't go to Photos: they are shared from the panel instead.
    func publish(_ file: URL) async {
        guard Self.isForPhotos(file.path) else { return exported = .saved(file) }
        isSaving = true
        defer { isSaving = false }
        switch await Files.saveToPhotos(file) {
        case .done: exported = .saved(file)
        case .notAllowed: exported = .notSaved(file, isAllowed: false)
        case .failed: exported = .notSaved(file, isAllowed: true)
        }
    }

    // MARK: Voice-over

    private var recorder: VoiceRecorder?
    private var isVoiceAlone = false
    private var voiceStart = 0.0
    /// Seconds recorded before the timeline went.
    private var lead: Double?

    /// Records while the timeline plays, heard or `alone`.
    func startVoice(alone: Bool) async {
        let isAllowed = await withCheckedContinuation { done in
            AVAudioSession.sharedInstance().requestRecordPermission { done.resume(returning: $0) }
        }
        guard isAllowed else {
            message = String(localized: "Allow the microphone for Gume in Settings")
            return
        }
        halt()
        activateSound(recording: true)
        let progress: (Double, Float) -> Void = { [weak self] seconds, level in
            Task { @MainActor in if self?.voice != nil { self?.voice = Voice(seconds: seconds, level: level) } }
        }
        recorder = VoiceRecorder(onProgress: progress) { [weak self] in
            Task { @MainActor in self?.stopVoice(keep: true) }
        }
        guard recorder != nil else { return message = Words.label("error.microphone") }
        (isVoiceAlone, voiceStart, lead) = (alone, playhead, nil)
        voice = Voice(seconds: 0, level: 0)
        play()
    }

    func stopVoice(keep: Bool) {
        guard let recorder else { return }
        self.recorder = nil
        voice = nil
        halt()
        let (at, lead) = (voiceStart, lead ?? 0)
        Task {
            guard let path = await background({ recorder.finish(keep: keep) }) else { return }
            await run("voice_over", ["path": path, "at": at, "lead": lead])
        }
    }
}

/// A number that any thread may read.
private final class Count: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0

    var now: Int { lock.withLock { value } }
    func next() -> Int { lock.withLock { value += 1; return value } }
}

/// Tells the time that passed, once for every frame of the screen.
@MainActor
private final class Clock: NSObject {
    private var link: CADisplayLink?
    private var last = 0.0
    private var tick: (Double) -> Void = { _ in }

    func start(_ tick: @escaping (Double) -> Void) {
        stop()
        self.tick = tick
        last = CACurrentMediaTime()
        link = CADisplayLink(target: self, selector: #selector(step))
        link?.preferredFrameRateRange = CAFrameRateRange(minimum: 24, maximum: 60, preferred: 60)
        link?.add(to: .main, forMode: .common)
    }

    func stop() {
        link?.invalidate()
        link = nil
    }

    @objc private func step() {
        let now = CACurrentMediaTime()
        tick(now - last)
        last = now
    }
}
