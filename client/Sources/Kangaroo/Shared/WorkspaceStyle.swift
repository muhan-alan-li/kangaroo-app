import AppKit
import SwiftUI

struct WorkspacePalette: DynamicProperty {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast

    var canvas: Color { color(0xf1f2f5, 0x121316) }
    var surface: Color { color(0xffffff, 0x191a1e) }
    var recessed: Color { color(0xf7f8fa, 0x1f2025) }
    var hover: Color { color(0xe8ebef, 0x24262c) }
    var selection: Color { color(0xe0e5ec, 0x2c3039) }
    var accent: Color { color(0x176763, 0x85d8cf) }
    var action: Color { color(0x1a655f, 0x24736d) }
    var muted: Color { color(0x57606d, 0xa4aab5) }
    var rule: Color {
        if contrast == .increased { return color(0x8b93a1, 0x737d8f) }
        return color(0xe3e6eb, 0x2d3037)
    }

    private func color(_ light: UInt32, _ dark: UInt32) -> Color {
        let rgb = scheme == .dark ? dark : light
        return Color(
            red: Double((rgb >> 16) & 0xff) / 255,
            green: Double((rgb >> 8) & 0xff) / 255,
            blue: Double(rgb & 0xff) / 255
        )
    }
}

enum WorkspaceType {
    static let title = Font.title3.weight(.semibold)
    static let detailTitle = Font.title2.weight(.semibold)
    static let metadata = Font.caption.monospacedDigit()
}

struct WorkspaceTitle: View {
    let title: String

    var body: some View {
        Text(title)
            .font(WorkspaceType.title)
            .accessibilityAddTraits(.isHeader)
    }
}

struct WorkspaceMark: View {
    private var palette = WorkspacePalette()
    private static let image = Bundle.main.url(forResource: "KangarooMark", withExtension: "svg")
        .flatMap(NSImage.init(contentsOf:))

    var body: some View {
        if let image = Self.image {
            Image(nsImage: image)
                .resizable()
                .renderingMode(.template)
                .scaledToFit()
                .padding(4)
                .frame(width: 24, height: 24)
                .foregroundStyle(palette.accent)
                .background(palette.selection, in: RoundedRectangle(cornerRadius: 6))
                .accessibilityHidden(true)
        }
    }
}

struct WorkspaceRule: View {
    var vertical = false
    private var palette = WorkspacePalette()
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        Rectangle()
            .fill(palette.rule)
            .frame(width: vertical ? 1 / displayScale : nil, height: vertical ? nil : 1 / displayScale)
            .accessibilityHidden(true)
    }
}

struct WorkspacePanel: ViewModifier {
    private var palette = WorkspacePalette()

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10)
        content
            .background(palette.surface, in: shape)
            .clipShape(shape)
            .overlay {
                shape.strokeBorder(palette.rule, lineWidth: 1)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
    }
}
