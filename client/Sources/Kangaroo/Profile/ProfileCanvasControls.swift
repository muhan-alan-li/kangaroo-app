import SwiftUI

/// Selection surfaces share the workspace palette while retaining native Button behavior.
struct CanvasTileChoice: View {
    let title: String
    let selected: Bool
    let action: () -> Void
    private var palette = WorkspacePalette()

    init(title: String, selected: Bool, action: @escaping () -> Void) {
        self.title = title
        self.selected = selected
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Text(title)
                    .font(.system(.callout, design: .rounded).weight(.semibold))
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? palette.accent : palette.muted)
            }
            .padding(12)
            .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
            .background(selected ? palette.selection : palette.recessed, in: RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).stroke(selected ? palette.accent : palette.rule))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityValue(selected ? "Selected" : "Not selected")
    }
}

struct CanvasChipChoice: View {
    let title: String
    let selected: Bool
    let action: () -> Void
    private var palette = WorkspacePalette()

    init(title: String, selected: Bool, action: @escaping () -> Void) {
        self.title = title
        self.selected = selected
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? palette.accent : palette.muted)
                Text(title).font(.system(.callout, design: .rounded).weight(.medium))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10).padding(.vertical, 8)
            .background(selected ? palette.selection : palette.recessed, in: Capsule())
            .overlay(Capsule().stroke(selected ? palette.accent : palette.rule))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityValue(selected ? "Selected" : "Not selected")
    }
}

struct CanvasSingleChoice: View {
    let title: String
    let selected: Bool
    let action: () -> Void

    private var palette = WorkspacePalette()

    init(title: String, selected: Bool, action: @escaping () -> Void) {
        self.title = title
        self.selected = selected
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: selected ? "circle.inset.filled" : "circle")
                    .foregroundStyle(selected ? palette.accent : palette.muted)
                Text(title).font(.system(.callout, design: .rounded).weight(.medium))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10).padding(.vertical, 8)
            .background(selected ? palette.selection : palette.recessed, in: Capsule())
            .overlay(Capsule().stroke(selected ? palette.accent : palette.rule))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityValue(selected ? "Selected" : "Not selected")
    }
}

/// The caller owns the editable input so its existing focus and submit handlers remain intact.
struct CanvasAgePresets<Input: View>: View {
    @Binding var age: String
    @ViewBuilder let input: Input

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                ForEach([7, 14, 30], id: \.self) { days in
                    CanvasChipChoice(title: "\(days) days", selected: age == String(days)) {
                        age = String(days)
                    }
                }
            }
            HStack(spacing: 8) {
                Text("Custom").foregroundStyle(.secondary)
                input
                Text("days").foregroundStyle(.secondary)
            }
        }
    }
}

/// Groups the caller's focusable salary fields and native currency picker.
struct CanvasSalaryLayout<Content: View>: View {
    @ViewBuilder let content: Content
    private var palette = WorkspacePalette()

    init(@ViewBuilder content: () -> Content) { self.content = content() }

    var body: some View {
        HStack(alignment: .top, spacing: 12) { content }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(palette.recessed, in: RoundedRectangle(cornerRadius: 9))
    }
}

struct CanvasEligibilityGroups: View {
    @Binding var canadaAuthorized: Bool
    @Binding var canadaSponsorship: Bool
    @Binding var usAuthorized: Bool
    @Binding var usSponsorship: Bool
    private var palette = WorkspacePalette()

    init(canadaAuthorized: Binding<Bool>, canadaSponsorship: Binding<Bool>,
         usAuthorized: Binding<Bool>, usSponsorship: Binding<Bool>) {
        _canadaAuthorized = canadaAuthorized
        _canadaSponsorship = canadaSponsorship
        _usAuthorized = usAuthorized
        _usSponsorship = usSponsorship
    }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            country("Canada") {
                Toggle("Authorized to work", isOn: $canadaAuthorized)
                Toggle("Need sponsorship", isOn: $canadaSponsorship)
            }
            country("United States") {
                Toggle("Authorized to work", isOn: $usAuthorized)
                Toggle("Need sponsorship", isOn: $usSponsorship)
            }
        }
    }

    private func country<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            Text(title).font(.system(.headline, design: .rounded))
            content().toggleStyle(.checkbox)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .padding(12)
        .background(palette.recessed, in: RoundedRectangle(cornerRadius: 9))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
    }
}
