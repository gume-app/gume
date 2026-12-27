import SwiftUI

/// The same colors as Gume on the desktop and on Android, always dark.
enum Palette {
    static let background = oklch(0.185, 0.012, 300)
    static let card = oklch(0.225, 0.013, 300)
    static let popover = oklch(0.27, 0.016, 300)
    static let primary = oklch(0.72, 0.17, 40)
    static let onPrimary = oklch(0.18, 0.03, 40)
    static let secondary = oklch(0.3, 0.016, 300)
    static let foreground = oklch(0.96, 0.004, 300)
    static let muted = oklch(0.7, 0.018, 300)
    static let destructive = oklch(0.68, 0.19, 25)
    static let gutter = oklch(0.16, 0.01, 300)
    static let trackVideo = oklch(0.5, 0.09, 285)
    static let trackOverlay = oklch(0.5, 0.11, 255)
    static let trackAudio = oklch(0.5, 0.085, 165)
    static let trackText = oklch(0.56, 0.13, 50)
    static let trackCaption = oklch(0.52, 0.13, 345)

    /// How the design system writes colors.
    private static func oklch(_ light: Double, _ chroma: Double, _ hue: Double) -> Color {
        let (a, b) = (chroma * cos(hue * .pi / 180), chroma * sin(hue * .pi / 180))
        let l = pow(light + 0.3963377774 * a + 0.2158037573 * b, 3)
        let m = pow(light - 0.1055613458 * a - 0.0638541728 * b, 3)
        let s = pow(light - 0.0894841775 * a - 1.2914855480 * b, 3)
        return Color(
            .sRGBLinear,
            red: max(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, 0),
            green: max(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, 0),
            blue: max(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s, 0))
    }
}

extension Color {
    /// 0xRRGGBB, as the engine writes colors.
    init(rgb: Int) {
        self.init(
            red: Double(rgb >> 16 & 255) / 255, green: Double(rgb >> 8 & 255) / 255, blue: Double(rgb & 255) / 255)
    }

    var rgb: Int {
        var (red, green, blue): (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
        UIColor(self).getRed(&red, green: &green, blue: &blue, alpha: nil)
        return [red, green, blue].reduce(0) { $0 << 8 | Int((min(max($1, 0), 1) * 255).rounded()) }
    }
}

/// 1:05.3
func clockText(_ seconds: Double) -> String {
    let tenths = Int((max(seconds, 0) * 10).rounded(.down))
    let (minutes, rest) = (tenths / 600, tenths % 600)
    let text = String(format: "%02d.%d", rest / 10, rest % 10)
    return minutes >= 60 ? String(format: "%d:%02d:", minutes / 60, minutes % 60) + text : "\(minutes):\(text)"
}

struct FilledButton: ButtonStyle {
    var isMain = true
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.semibold))
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .foregroundColor(isMain ? Palette.onPrimary : Palette.foreground)
            .background(isMain ? Palette.primary : Palette.secondary, in: RoundedRectangle(cornerRadius: 10))
            .opacity(!isEnabled ? 0.4 : configuration.isPressed ? 0.75 : 1)
    }
}

/// An icon alone, as large as a finger.
struct IconButton: View {
    let icon: String
    let label: LocalizedStringKey
    let action: () -> Void

    init(_ icon: String, _ label: LocalizedStringKey, action: @escaping () -> Void) {
        (self.icon, self.label, self.action) = (icon, label, action)
    }

    var body: some View {
        Button(action: action) {
            Image(systemName: icon).font(.system(size: 18, weight: .medium)).frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}
