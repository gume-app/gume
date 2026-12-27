import AVFoundation
import Photos
import SwiftUI
import UniformTypeIdentifiers

/// Where the app keeps what is the person's, and how files come in and out.
enum Files {
    static let data = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("Gume", isDirectory: true)
    static let media = data.appendingPathComponent("media", isDirectory: true)
    static let recordings = data.appendingPathComponent("recordings", isDirectory: true)
    /// In Files, under the app's name, so projects can be copied out.
    static let projects = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    /// Exports, until they are shared.
    static let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("Gume exports", isDirectory: true)

    /// Longest side of a photo: more is never seen, and takes hundreds of megabytes.
    private static let photoSide = 4096
    /// Photos the engine reads by itself.
    private static let photos: Set<String> = ["png", "jpg", "jpeg", "webp", "bmp"]

    static func prepare() {
        #if targetEnvironment(macCatalyst)
        // Tried on a Mac outside a sandbox, these would be the person's folders.
        precondition(NSHomeDirectory().contains("/Library/Containers/"), "Gume only runs in a sandbox")
        #endif
        // Models can be downloaded again: they stay out of iCloud's backup.
        var models = data.appendingPathComponent("models", isDirectory: true)
        let folders = [data, media, models, projects, caches]
        for folder in folders { try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? models.setResourceValues(values)
        offerFonts()
    }

    /// The engine looks for fonts in the home's Library/Fonts: the app's own
    /// are put there as links, for iPhones that show it none of the system's.
    private static func offerFonts() {
        let folder = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Fonts", isDirectory: true)
        let manager = FileManager.default
        try? manager.createDirectory(at: folder, withIntermediateDirectories: true)
        for font in Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? [] {
            let link = folder.appendingPathComponent(font.lastPathComponent)
            // The app moves with every update, so a link is made again; a
            // font that is there for real is left alone.
            if (try? manager.destinationOfSymbolicLink(atPath: link.path)) != nil { try? manager.removeItem(at: link) }
            try? manager.createSymbolicLink(at: link, withDestinationURL: font)
        }
    }

    /// A place for a file that comes in, in a folder of its own: its name
    /// shows in the library.
    static func place(named name: String) throws -> URL {
        let folder = media.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder.appendingPathComponent(name.isEmpty ? "media" : name)
    }

    /// Copies a file in, by cloning when it is on the same disk.
    static func bring(_ file: URL) throws -> URL {
        let isOurs = file.startAccessingSecurityScopedResource()
        defer { if isOurs { file.stopAccessingSecurityScopedResource() } }
        let target = try place(named: file.lastPathComponent)
        do {
            try FileManager.default.copyItem(at: file, to: target)
            return try readable(target)
        } catch {
            discard(target)
            throw error
        }
    }

    /// Throws away what `bring` made, with its folder.
    static func discard(_ file: URL) { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }

    /// HEIC and huge photos become ones the engine can read.
    private static func readable(_ file: URL) throws -> URL {
        guard let type = UTType(filenameExtension: file.pathExtension), type.conforms(to: .image), type != .gif,
            let source = CGImageSourceCreateWithURL(file as CFURL, nil),
            let about = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        else { return file }
        let side = max(about[kCGImagePropertyPixelWidth] as? Int ?? 0, about[kCGImagePropertyPixelHeight] as? Int ?? 0)
        let isUpright = (about[kCGImagePropertyOrientation] as? Int ?? 1) == 1
        if side <= photoSide, isUpright, photos.contains(file.pathExtension.lowercased()) { return file }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: min(side, photoSide),
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return file }
        let isClear = about[kCGImagePropertyHasAlpha] as? Bool ?? false
        let made = file.deletingPathExtension().appendingPathExtension(isClear ? "png" : "jpg")
        let fresh = file.deletingLastPathComponent().appendingPathComponent("new")
        let kind = (isClear ? UTType.png : .jpeg).identifier as CFString
        guard let target = CGImageDestinationCreateWithURL(fresh as CFURL, kind, 1, nil) else { return file }
        CGImageDestinationAddImage(target, image, [kCGImageDestinationLossyCompressionQuality: 0.95] as CFDictionary)
        guard CGImageDestinationFinalize(target) else { return file }
        try FileManager.default.removeItem(at: file)
        try FileManager.default.moveItem(at: fresh, to: made)
        return made
    }

    static var room: Int64 {
        let values = try? data.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return values?.volumeAvailableCapacityForImportantUsage ?? 0
    }

    enum Saved { case done, notAllowed, failed }

    /// Puts a video, GIF or picture in Photos, only ever adding to it.
    static func saveToPhotos(_ file: URL) async -> Saved {
        #if targetEnvironment(macCatalyst)
        return .failed  // A trial on a Mac stays out of its Photos.
        #else
        let answer = await PHPhotoLibrary.requestAuthorization(for: .addOnly)
        guard answer == .authorized || answer == .limited else { return .notAllowed }
        let isVideo = UTType(filenameExtension: file.pathExtension)?.conforms(to: .movie) ?? false
        do {
            try await PHPhotoLibrary.shared().performChanges {
                let request = PHAssetCreationRequest.forAsset()
                request.addResource(with: isVideo ? .video : .photo, fileURL: file, options: nil)
            }
            return .done
        } catch {
            return .failed
        }
        #endif
    }
}

/// What the photo picker gives: a file, copied to where the app keeps them.
struct Picked: Transferable {
    let file: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { try Picked(file: Files.bring($0.file)) }
        FileRepresentation(importedContentType: .image) { try Picked(file: Files.bring($0.file)) }
    }
}
