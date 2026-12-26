import SwiftUI

@main
struct GumeApp: App {
    init() {
        Files.prepare()
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        Engine.start(dataFolder: Files.data, version: version ?? "0")
    }

    var body: some Scene {
        WindowGroup {
            Root().preferredColorScheme(.dark).tint(Palette.primary)
        }
    }
}

/// The home screen, or the open edit.
struct Root: View {
    @State private var editor: Editor?
    @State private var isClosing = false

    var body: some View {
        ZStack {
            Palette.background.ignoresSafeArea()
            if let editor {
                EditorView(editor: editor, close: close)
            } else {
                HomeView { editor = Editor($0) }
            }
        }
        .foregroundColor(Palette.foreground)
        .onOpenURL { file in
            // A project from Files or another app: a copy of it is opened.
            guard file.isFileURL, file.pathExtension == Project.kind, editor == nil else { return }
            let isOurs = file.startAccessingSecurityScopedResource()
            defer { if isOurs { file.stopAccessingSecurityScopedResource() } }
            if file.deletingLastPathComponent().standardizedFileURL == Files.projects.standardizedFileURL {
                editor = Editor(file)
            } else {
                let name = file.deletingPathExtension().lastPathComponent
                Project(file: file, changed: .now).duplicate(as: name)
                if let copy = Project.all().first { editor = Editor(copy.file) }
            }
        }
    }

    private func close() {
        guard let open = editor, !isClosing else { return }
        isClosing = true
        Task {
            await open.close()
            editor = nil
            isClosing = false
        }
    }
}
