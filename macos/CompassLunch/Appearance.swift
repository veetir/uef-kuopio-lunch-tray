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

    private var nsColor: NSColor {
        switch self {
        case .system: .controlAccentColor
        case .blue: .systemBlue
        case .orange: .systemOrange
        case .graphite: .systemGray
        }
    }
}

enum AppAppearance {
    static let preferredColorScheme: ColorScheme? = nil
}

struct LunchTrayPanelBackground: View {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast

    let cornerRadius: CGFloat

    var body: some View {
        ZStack {
            if reduceTransparency {
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(Color(nsColor: .windowBackgroundColor))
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
