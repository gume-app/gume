import SwiftUI

/// A saved project, as the home screen shows it.
struct Project: Identifiable, Equatable {
    static let kind = "gume"

    let file: URL
    let changed: Date
    var id: URL { file }

    /// The name the person gave it, or nil for the one it was first saved under.
    var name: String? {
        let name = file.deletingPathExtension().lastPathComponent
        return name.range(of: #"^Project \d{13}$"#, options: .regularExpression) == nil ? name : nil
    }

    /// Newest first.
    static func all() -> [Project] {
        let files = try? FileManager.default.contentsOfDirectory(
            at: Files.projects, includingPropertiesForKeys: [.contentModificationDateKey])
        return (files ?? []).filter { $0.pathExtension == kind }.map { file in
            let changed = try? file.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
            return Project(file: file, changed: changed ?? .distantPast)
        }.sorted { $0.changed > $1.changed }
    }

    static func newFile() -> URL {
        Files.projects.appendingPathComponent("Project \(Int(Date().timeIntervalSince1970 * 1000)).\(kind)")
    }

    /// False when there is already one of that name.
    func rename(to name: String) -> Bool {
        let target = Self.file(named: name)
        if target == file { return true }
        return (try? FileManager.default.moveItem(at: file, to: target)) != nil
    }

    func duplicate(as name: String) {
        let names = [name] + (2...99).map { "\(name) \($0)" }
        let target = names.map(Self.file(named:)).first { !FileManager.default.fileExists(atPath: $0.path) }
        if let target { try? FileManager.default.copyItem(at: file, to: target) }
    }

    func delete() { try? FileManager.default.removeItem(at: file) }

    private static func file(named name: String) -> URL {
        let safe = name.map { $0 == "/" || $0 == ":" || $0.isNewline ? "-" : $0 }.prefix(60)
        let trimmed = String(safe).trimmingCharacters(in: .whitespaces).drop { $0 == "." }
        return Files.projects.appendingPathComponent("\(trimmed.isEmpty ? "Project" : String(trimmed)).\(kind)")
    }

    /// Deletes what no project uses any more: files copied in, voice-overs,
    /// and exports that were left. Call it while no edit is open.
    static func forgetUnused() {
        let manager = FileManager.default
        func inside(_ folder: URL) -> [URL] {
            (try? manager.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        }
        var unused = inside(Files.media) + inside(Files.recordings)
        for project in all() where !unused.isEmpty {
            // One that can't be read may need any of them.
            guard let text = try? String(contentsOf: project.file, encoding: .utf8) else { return }
            unused.removeAll { text.contains($0.lastPathComponent) }
        }
        for file in unused + inside(Files.caches) { try? manager.removeItem(at: file) }
    }

    struct Peek { let picture: CGImage?; let duration: Double }

    /// Its length and a frame, kept until the file changes.
    func peek() async -> Peek {
        let key = "\(file.lastPathComponent)-\(Int(changed.timeIntervalSince1970 * 1000))" as NSString
        if let known = Self.peeks.object(forKey: key) { return known.peek }
        let made = await Self.peeking.open(file)
        Self.peeks.setObject(Kept(made), forKey: key)
        return made
    }

    private final class Kept { let peek: Peek; init(_ peek: Peek) { self.peek = peek } }
    private static let peeks = NSCache<NSString, Kept>()
    private static let peeking = Peeking()

    /// Each look opens the project in the engine: one at a time.
    private actor Peeking {
        func open(_ file: URL) -> Peek {
            let engine = Engine()
            let state = engine.command("open", ["path": file.path])
            let duration = state["duration"].double(0)
            guard duration > 0 else { return Peek(picture: nil, duration: 0) }
            // A little in: the first frame is often black.
            let picture = engine.frame(at: min(1, duration / 3), width: 360, height: 360, playing: false)
            return Peek(picture: picture, duration: duration)
        }
    }
}
