import SwiftUI

struct AboutView: View {
    @Environment(\.dismiss) private var dismiss

    private static let licences = [
        ("Gume", "Gume-LICENSE"), ("FFmpeg", "FFmpeg-LICENSE"), ("Rust", "Rust-libraries-LICENSE"), ("Inter", "Inter-LICENSE"),
        ("Selfie segmentation", "Selfie-segmentation-LICENSE"),
    ]

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text("Free video editor, with no account, ads or watermark. Your videos never leave this device.")
                    LabeledContent("Version", value: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")
                    link("Website", "https://gume-app.github.io/gume/")
                    link("Privacy policy", "https://gume-app.github.io/gume/privacidade-ios.html")
                    link("Source code", "https://github.com/gume-app/gume")
                }
                Section("Licences") {
                    Text("This app uses libraries from the FFmpeg project under the LGPL 2.1, unmodified. They are separate files inside the app, and anyone may replace them in a build of their own.")
                        .font(.footnote)
                    link("Source code of FFmpeg 8.1.3", "https://ffmpeg.org/releases/ffmpeg-8.1.3.tar.xz")
                    ForEach(Self.licences, id: \.1) { name, file in NavigationLink(name) { LicenceView(file: file).navigationTitle(name) } }
                }
            }
            .navigationTitle("About")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }

    private func link(_ label: LocalizedStringKey, _ address: String) -> some View {
        Link(label, destination: URL(string: address)!)
    }
}

private struct LicenceView: View {
    let file: String
    @State private var lines: [String] = []

    var body: some View {
        ScrollView {
            // Hundreds of pages: only those in sight are laid out.
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(lines.indices, id: \.self) { Text(verbatim: lines[$0]).font(.caption.monospaced()) }
            }
            .padding()
        }
        .task {
            guard let url = Bundle.main.url(forResource: file, withExtension: "txt") else { return }
            lines = (try? String(contentsOf: url, encoding: .utf8))?.components(separatedBy: "\n") ?? []
        }
    }
}
