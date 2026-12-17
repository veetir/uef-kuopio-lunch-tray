import AppKit
import SwiftUI

enum AppAccent: String, CaseIterable, Identifiable {
    case system
    case blue
    case orange
    case graphite

    var id: String { rawValue }

    var title: String {
        switch self {
        case .system: "System"
        case .blue: "Blue"
        case .orange: "Orange"
        case .graphite: "Graphite"
        }
    }

    var color: Color {
        Color(nsColor: nsColor)
    }

    var overridesSystemAccent: Bool {
        self != .system
    }

    // In light mode the system blue, orange and grey fall below the 3:1
    // that icons need against the light panel, so light mode uses deeper
    // shades (at least 3.2:1 even with a dark desktop behind the glass).
    // Dark mode keeps the system colours. "System" follows the Mac's own
    // accent setting.
    private var nsColor: NSColor {
        switch self {
        case .system: .controlAccentColor
        case .blue: .lightDark(light: 0x0062CC, dark: .systemBlue)
        case .orange: .lightDark(light: 0xC93400, dark: .systemOrange)
        case .graphite: .lightDark(light: 0x636366, dark: .systemGray)
        }
    }
}

extension NSColor {
    static func hex(_ value: Int) -> NSColor {
        NSColor(
            srgbRed: CGFloat((value >> 16) & 0xFF) / 255,
            green: CGFloat((value >> 8) & 0xFF) / 255,
            blue: CGFloat(value & 0xFF) / 255,
            alpha: 1
        )
    }

    static func isDark(_ appearance: NSAppearance) -> Bool {
        appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    /// A fixed colour in light mode, a system colour in dark mode.
    static func lightDark(light: Int, dark: NSColor) -> NSColor {
        NSColor(name: nil) { isDark($0) ? dark : .hex(light) }
    }
}

/// The tint for dishes whose name or ingredients mention a highlighted ingredient,
/// as in the iOS app (starred meals only get a star). One global choice:
/// usually the ingredient is something to avoid (red), but whether it means
/// "watch out" or "for me" (green, blue) is up to the user.
enum HighlightColor: String, CaseIterable, Identifiable {
    case blue, green, orange, red

    var id: String { rawValue }

    var title: String {
        switch self {
        case .blue: "Blue"
        case .green: "Green"
        case .orange: "Orange"
        case .red: "Red"
        }
    }

    private var system: NSColor {
        switch self {
        case .blue: .systemBlue
        case .green: .systemGreen
        case .orange: .systemOrange
        case .red: .systemRed
        }
    }

    /// The colour as a swatch in Settings.
    var swatch: Color { Color(nsColor: system) }


    /// The row tint: 14 % in light mode, 20 % in dark mode, light enough
    /// that the panel's text keeps AA contrast on it.
    var fill: Color {
        let system = system
        return Color(nsColor: NSColor(name: nil) { appearance in
            system.withAlphaComponent(NSColor.isDark(appearance) ? 0.2 : 0.14)
        })
    }
}

// Text colours that meet WCAG AA (4.5:1) on the panel. The panel is 75 %
// window colour over Liquid Glass, so what shows through varies: over a
// black desktop the light panel darkens to about #C9C9C9. The system's
// secondary label (black at 50 %) reaches only 3.5 to 3.9:1 on it in light
// mode; in dark mode it passes (4.9:1 or more), so dark mode keeps it.
extension Color {
    /// Secondary text, solid so it also holds AA on a highlighted row's
    /// tint: #4A4A4F in light mode (at least 4.6:1 on any tint, 5.3:1 on the
    /// bare panel), #C0C0C5 in dark mode (at least 4.5:1 on any tint).
    static let secondaryText = Color(nsColor: NSColor(name: nil) { appearance in
        switch appearance.bestMatch(from: [
            .aqua, .darkAqua,
            .accessibilityHighContrastAqua, .accessibilityHighContrastDarkAqua
        ]) {
        case .darkAqua:
            return .hex(0xC0C0C5)
        case .accessibilityHighContrastDarkAqua:
            return .hex(0xD8D8DC)
        case .accessibilityHighContrastAqua:
            return .hex(0x3A3A3E)
        default:
            return .hex(0x4A4A4F)
        }
    })

    /// Warning text: the system orange is under 2:1 on the light panel, so
    /// light mode uses #9A2900 (at least 4.7:1).
    static let warningText = Color(nsColor: .lightDark(light: 0x9A2900, dark: .systemOrange))
}

enum AppAppearance {
    static let preferredColorScheme: ColorScheme? = nil
}

// The panel's type scale: five sizes of the system font, with weight and
// colour (not extra sizes) carrying the rest of the hierarchy.
enum LunchTrayFont {
    /// Restaurant name and other panel titles.
    static let title = Font.system(size: 15, weight: .semibold)
    /// Main dish names.
    static let mainDish = Font.system(size: 15, weight: .semibold)
    /// Side dish names.
    static let body = Font.system(size: 14)
    /// Menu category and price headers.
    static let bodyStrong = Font.system(size: 14, weight: .semibold)
    /// Date line, compact dish names, notices.
    static let small = Font.system(size: 13)
    static let smallStrong = Font.system(size: 13, weight: .semibold)
    /// Allergens, ingredients, descriptions.
    static let detail = Font.system(size: 12)
    /// Small section labels such as "Ingredients".
    static let label = Font.system(size: 11, weight: .semibold)
    /// The restaurant counter.
    static let caption = Font.system(size: 11)
}

struct LunchTrayPanelBackground: View {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.colorScheme) private var colorScheme

    let cornerRadius: CGFloat

    var body: some View {
        ZStack {
            if reduceTransparency {
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(Color(nsColor: .windowBackgroundColor))
            } else if #available(macOS 26.0, *) {
                // Glass adapts to what is behind it, so over light windows it
                // turns mid-grey even in dark mode. A dark tint keeps the
                // dark-mode text and accent icons readable.
                Color.clear
                    .glassEffect(
                        colorScheme == .dark
                            ? .regular.tint(.black.opacity(0.45))
                            : .regular,
                        in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    )
                    .glassEffectTransition(.materialize)
                // Over a colourful background the glass lets strong colours
                // through the menu text. A mostly opaque window-colour layer
                // keeps the glass edges but puts the menu first.
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(Color(nsColor: .windowBackgroundColor).opacity(0.75))
            } else {
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(.ultraThickMaterial)
            }

            if colorSchemeContrast == .increased {
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(
                        Color(nsColor: .separatorColor),
                        lineWidth: 1
                    )
            }
        }
    }
}

struct LunchTrayIconButtonStyle: ButtonStyle {
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityShowBorders) private var accessibilityShowBorders

    private var showsBorder: Bool {
        colorSchemeContrast == .increased || accessibilityShowBorders
    }

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .frame(width: 24, height: 24)
            .contentShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            .background {
                if showsBorder {
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(Color(nsColor: .controlBackgroundColor))
                }
            }
            .overlay {
                if showsBorder {
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(
                            Color(nsColor: .separatorColor),
                            lineWidth: colorSchemeContrast == .increased ? 1.5 : 1
                        )
                }
            }
            .scaleEffect(configuration.isPressed ? 0.82 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
            .opacity(
                isEnabled
                    ? (configuration.isPressed ? 0.65 : 1)
                    : 0.35
            )
    }
}

extension View {
    @ViewBuilder
    func lunchTrayAppearance(accent: AppAccent) -> some View {
        if accent.overridesSystemAccent {
            tint(accent.color)
                .preferredColorScheme(AppAppearance.preferredColorScheme)
        } else {
            preferredColorScheme(AppAppearance.preferredColorScheme)
        }
    }
}

/// Page dots as on Apple platforms: all the same size, the current one
/// darker. Only the shade changes, so moving between pages is a quiet
/// cross-fade rather than a sliding pill. Used by first-time setup and the panel
/// header.
struct PageDots: View {
    let count: Int
    let index: Int
    /// When given, each dot is a button that jumps to its page.
    var select: ((Int) -> Void)?

    var body: some View {
        // Clickable dots get a 12 × 14 pt target each; the dots themselves
        // stay 6 pt with 6 pt gaps, so both versions look the same.
        HStack(spacing: select == nil ? 6 : 0) {
            ForEach(0..<count, id: \.self) { page in
                if let select {
                    Button { select(page) } label: {
                        dot(page)
                            .frame(width: 12, height: 14)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(page + 1)")
                    .accessibilityAddTraits(page == index ? .isSelected : [])
                } else {
                    dot(page)
                }
            }
        }
    }

    private func dot(_ page: Int) -> some View {
        Circle()
            .fill(page == index ? Color.primary.opacity(0.85) : Color.primary.opacity(0.22))
            .frame(width: 6, height: 6)
    }
}
