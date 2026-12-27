import SwiftUI

/// A slider whose drag is one step to undo.
struct LiveSlider: View {
    let label: LocalizedStringKey
    let value: Double
    let range: ClosedRange<Double>
    /// Where a tap on the number brings it back to.
    var resting: Double?
    var format: (Double) -> String = LiveSlider.percent
    /// With `true` while the finger is on it.
    let change: (Double, Bool) -> Void
    let done: () -> Void
    @State private var held: Double?

    static func percent(_ value: Double) -> String { "\(Int((value * 100).rounded()))%" }
    static func seconds(_ value: Double) -> String { String(format: "%.1f s", value) }
    static func degrees(_ value: Double) -> String { "\(Int(value.rounded()))°" }
    static func times(_ value: Double) -> String { String(format: "%.2f×", value) }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(label).font(.subheadline).foregroundColor(Palette.muted)
                Spacer()
                Button(format(held ?? value)) { if let resting { change(resting, false) } }
                    .buttonStyle(.plain).font(.subheadline.monospacedDigit()).frame(minHeight: 28)
                    .disabled(resting == nil || resting == value)
            }
            Slider(value: Binding(get: { min(max(held ?? value, range.lowerBound), range.upperBound) }, set: { move($0) }), in: range) {
                Text(label)
            } onEditingChanged: { isHeld in
                if !isHeld {
                    done()
                    held = nil
                }
            }
        }
    }

    private func move(_ value: Double) {
        guard value != held else { return }
        held = value
        change(value, true)
    }
}

/// Choices in a row that scrolls; the chosen one is orange.
struct Chips<Value: Hashable>: View {
    let choices: [(Value, String)]
    let chosen: Value?
    let choose: (Value) -> Void

    init(_ choices: [(Value, String)], _ chosen: Value?, choose: @escaping (Value) -> Void) {
        (self.choices, self.chosen, self.choose) = (choices, chosen, choose)
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(choices, id: \.0) { value, label in
                    Button(label) { choose(value) }
                        .buttonStyle(.plain)
                        .font(.subheadline.weight(.medium))
                        .padding(.horizontal, 14).frame(minHeight: 40)
                        .foregroundColor(value == chosen ? Palette.onPrimary : Palette.foreground)
                        .background(value == chosen ? Palette.primary : Palette.secondary, in: Capsule())
                        .accessibilityAddTraits(value == chosen ? .isSelected : [])
                }
            }
        }
    }
}

extension Chips where Value == String {
    init(_ choices: [Choice], _ chosen: String?, choose: @escaping (String) -> Void) {
        self.init(choices.map { ($0.value, $0.label) }, chosen, choose: choose)
    }
}

/// Choices shown by a picture of each, on the person's own clip.
struct Cards: View {
    let choices: [Choice]
    let chosen: Set<String>
    /// Words are shown whole; pictures fill the card.
    var isWords = false
    let picture: (String) -> CGImage?
    let choose: (String) -> Void

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 78, maximum: 120), spacing: 10)], spacing: 12) {
            ForEach(choices) { choice in
                Button { choose(choice.value) } label: {
                    VStack(spacing: 4) {
                        ZStack {
                            Palette.secondary
                            if let picture = picture(choice.value) {
                                Image(decorative: picture, scale: 1).resizable()
                                    .aspectRatio(contentMode: isWords ? .fit : .fill).padding(isWords ? 4 : 0)
                                    .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity)
                            }
                        }
                        .aspectRatio(1.25, contentMode: .fit)
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        .overlay {
                            if chosen.contains(choice.value) {
                                RoundedRectangle(cornerRadius: 8).strokeBorder(Palette.primary, lineWidth: 2.5)
                            }
                        }
                        Text(choice.label).font(.caption).lineLimit(1)
                            .foregroundColor(chosen.contains(choice.value) ? Palette.primary : Palette.foreground)
                    }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(choice.label)
                .accessibilityAddTraits(chosen.contains(choice.value) ? .isSelected : [])
            }
        }
    }
}

struct Heading: View {
    let text: LocalizedStringKey
    init(_ text: LocalizedStringKey) { self.text = text }
    var body: some View { Text(text).font(.subheadline.weight(.semibold)).padding(.top, 4) }
}

struct Hint: View {
    let text: LocalizedStringKey
    init(_ text: LocalizedStringKey) { self.text = text }
    var body: some View {
        Text(text).font(.footnote).foregroundColor(Palette.muted).fixedSize(horizontal: false, vertical: true)
    }
}

struct ColorRow: View {
    let label: LocalizedStringKey
    let rgb: Int
    let change: (Int) -> Void
    /// The system's picker says every step: the last of them counts.
    @State private var pending: Task<Void, Never>?

    var body: some View {
        ColorPicker(label, selection: Binding(get: { Color(rgb: rgb) }, set: { color in
            pending?.cancel()
            pending = Task {
                try? await Task.sleep(nanoseconds: 120_000_000)
                if !Task.isCancelled { change(color.rgb) }
            }
        }), supportsOpacity: false)
        .font(.subheadline)
        .frame(minHeight: 40)
    }
}

/// What goes on in the background, and a way to stop it.
struct ProgressRow: View {
    let progress: Double?
    let cancel: () -> Void

    var body: some View {
        HStack {
            ProgressView(value: progress).progressViewStyle(.linear)
            if let progress { Text(LiveSlider.percent(progress)).font(.caption.monospacedDigit()) }
            IconButton("xmark", "Cancel", action: cancel)
        }
    }
}

/// A model that is downloaded once, chosen or not.
struct ModelRow: View {
    let choice: Choice
    let isChosen: Bool
    let job: JSON
    let choose: () -> Void
    let download: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Button(action: choose) {
                    HStack(spacing: 12) {
                        Image(systemName: isChosen ? "largecircle.fill.circle" : "circle")
                            .foregroundColor(isChosen ? Palette.primary : Palette.muted)
                        VStack(alignment: .leading) {
                            Text(choice.label).font(.subheadline)
                            if choice.megabytes > 0 {
                                Text(choice.isDownloaded ? "Ready, \(choice.megabytes) MB" : "Download of \(choice.megabytes) MB")
                                    .font(.caption).foregroundColor(Palette.muted)
                            }
                        }
                        Spacer()
                    }
                    .frame(minHeight: 48)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                if !choice.isDownloaded, !job.isThere {
                    IconButton("arrow.down.circle", "Download", action: download)
                }
            }
            if job.isThere, job["quality"].string == choice.value {
                ProgressRow(progress: job["progress"].double, cancel: cancel)
            }
        }
    }
}
