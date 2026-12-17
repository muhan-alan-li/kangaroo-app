import SwiftUI

struct ProfileStyleTitle: View {
    let title: String

    var body: some View {
        Text(title)
            .font(titleFont)
            .accessibilityAddTraits(.isHeader)
    }

    private var titleFont: Font {
        .system(.title2, design: .rounded).weight(.bold)
    }
}

struct ProfileFieldLayout<Content: View>: View {
    let label: String
    let optional: Bool
    let onboarding: Bool
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            VStack(alignment: .leading, spacing: 2) {
                Text(label).font(.system(.headline, design: .rounded).weight(.semibold))
                if optional && !onboarding {
                    Text("Optional").font(.caption).foregroundStyle(.secondary)
                }
            }
            VStack(alignment: .leading, spacing: 8) {
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
