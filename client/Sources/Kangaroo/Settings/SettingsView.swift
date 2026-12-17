import AppKit
import SwiftUI

/// The wire spellings match the Rust client's saved preferences.
struct SettingsShortcut {
    static let scanDefault = "cmd-r"
    static let filterDefault = "cmd-f"

    let key: KeyEquivalent
    let modifiers: EventModifiers

    init?(wireValue: String) {
        let parts = wireValue.split(separator: "-", omittingEmptySubsequences: false)
        guard let character = parts.last,
              character.utf8.count == 1,
              let byte = character.utf8.first,
              (97...122).contains(byte) || (48...57).contains(byte),
              let key = character.first else { return nil }

        switch Array(parts.dropLast()) {
        case ["cmd"] where ["r", "f"].contains(character):
            modifiers = .command
        case ["cmd", "shift"]:
            modifiers = [.command, .shift]
        case ["alt", "cmd"]:
            modifiers = [.option, .command]
        case ["alt", "cmd", "shift"]:
            modifiers = [.option, .command, .shift]
        default:
            return nil
        }
        self.key = KeyEquivalent(key)
    }

    private init(defaultKey: Character) {
        key = KeyEquivalent(defaultKey)
        modifiers = .command
    }

    static func scan(_ wireValue: String) -> Self {
        (wireValue == filterDefault ? nil : Self(wireValue: wireValue)) ?? Self(defaultKey: "r")
    }

    static func filter(_ wireValue: String) -> Self {
        (wireValue == scanDefault ? nil : Self(wireValue: wireValue)) ?? Self(defaultKey: "f")
    }

    static func validatedPair(scan: String, filter: String) -> (scan: String, filter: String) {
        guard scan != filter, scan != filterDefault, filter != scanDefault,
              Self(wireValue: scan) != nil, Self(wireValue: filter) != nil else {
            return (scanDefault, filterDefault)
        }
        return (scan, filter)
    }

    fileprivate var label: String {
        let symbols = (modifiers.contains(.option) ? "⌥" : "") +
            (modifiers.contains(.shift) ? "⇧" : "") + "⌘"
        return symbols + String(key.character).uppercased()
    }
}

struct SettingsView: View {
    @ObservedObject var model: AppModel
    @State private var recording: ShortcutAction?
    @State private var shortcutError: String?
    @State private var pane: Pane = ProcessInfo.processInfo.arguments.contains("--profile") ? .profile : .general
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openWindow) private var openWindow
    private var palette = WorkspacePalette()

    private enum Pane { case general, profile, inference }

    private enum ShortcutAction: String, CaseIterable, Identifiable {
        case scan = "Scan now"

        var id: Self { self }

        @MainActor
        func shortcut(_ model: AppModel) -> SettingsShortcut {
            SettingsShortcut.scan(model.scanShortcut)
        }
    }

    var body: some View {
        TabView(selection: $pane) {
            general
                .tabItem { Label("General", systemImage: "gearshape") }
                .tag(Pane.general)
            profile
                .tabItem { Label("Profile", systemImage: "person.crop.circle") }
                .tag(Pane.profile)
            InferenceSettingsView(model: model)
                .tabItem { Label("Inference", systemImage: "sparkles") }
                .tag(Pane.inference)
        }
        .frame(width: 560, height: 450)
        .background(palette.canvas)
        .onChange(of: pane) { _, _ in stopRecording() }
        .onDisappear(perform: stopRecording)
    }

    @ViewBuilder private var profile: some View {
        if model.snapshot == nil {
            switch model.connection {
            case .connecting, .connected:
                ProgressView("Connecting to Kangaroo…")
            case .disconnected(let reason):
                ContentUnavailableView {
                    Label("Server Unavailable", systemImage: "exclamationmark.circle")
                } description: {
                    Text(reason)
                } actions: {
                    Button("Try Again", action: model.refresh)
                }
            }
        } else if model.setupRequired {
            ContentUnavailableView {
                Label("Profile Setup", systemImage: "person.crop.circle")
            } actions: {
                Button("Open Setup", action: openSetup)
            }
        } else {
            ProfileEditor(model: model, onboarding: false, openSetup: openSetup)
        }
    }

    private func openSetup() {
        model.walkThroughSetup()
        openWindow(id: "dashboard")
        dismiss()
    }

    private var general: some View {
        Form {
            Section("Appearance") {
                Picker("Theme", selection: Binding(
                    get: { model.appearance },
                    set: { value in
                        stopRecording()
                        model.setAppearance(value)
                    }
                )) {
                    ForEach(AppAppearance.allCases, id: \.self) { appearance in
                        Text(appearance.rawValue.capitalized).tag(appearance)
                    }
                }
                .pickerStyle(.segmented)
            }

            Section("Keyboard Shortcuts") {
                ForEach(ShortcutAction.allCases) { action in
                    shortcutRow(action)
                }
                if let shortcutError {
                    Text(shortcutError)
                        .foregroundStyle(.red)
                }
                HStack {
                    Spacer()
                    Button("Restore Defaults") {
                        stopRecording()
                        model.setShortcuts(
                            scan: SettingsShortcut.scanDefault, filter: SettingsShortcut.filterDefault
                        )
                    }
                    .disabled(recording == nil && model.scanShortcut == SettingsShortcut.scanDefault &&
                                model.filterShortcut == SettingsShortcut.filterDefault)
                }
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .background {
            if recording != nil {
                ShortcutCapture(handleKey: recordKey, cancel: stopRecording)
                    .frame(width: 0, height: 0)
                    .accessibilityHidden(true)
            }
        }
    }

    private func shortcutRow(_ action: ShortcutAction) -> some View {
        let label = recording == action ? "Press shortcut…" : action.shortcut(model).label
        return LabeledContent(action.rawValue) {
            Button(label) {
                let wasRecording = recording == action
                stopRecording()
                if !wasRecording {
                    recording = action
                }
            }
            .accessibilityLabel("\(action.rawValue) shortcut, \(label)")
            .help(recording == action ? "Press Escape to cancel" : "Record a new shortcut")
        }
    }

    private func stopRecording() {
        recording = nil
        shortcutError = nil
    }

    /// Returns true for a keystroke consumed by the recorder.
    private func recordKey(_ event: NSEvent) -> Bool {
        guard recording != nil else { return false }
        let key = event.characters(byApplyingModifiers: [])?.lowercased() ?? ""
        let flags = event.modifierFlags.intersection([.command, .shift, .option, .control, .function])

        if key == "\u{1B}" {
            stopRecording()
            return true
        }

        // Let the regular AppKit commands and focus navigation keep working.
        if key == "\t" || (flags == .command && [",", "`", "h", "m", "q", "w"].contains(key)) {
            stopRecording()
            return false
        }
        if event.isARepeat { return true }

        let stroke: String
        switch flags {
        case .command: stroke = "cmd-\(key)"
        case [.command, .shift]: stroke = "cmd-shift-\(key)"
        case [.option, .command]: stroke = "alt-cmd-\(key)"
        case [.option, .command, .shift]: stroke = "alt-cmd-shift-\(key)"
        default: stroke = ""
        }

        // The filter shortcut is still stored in the preferences document, but
        // the search field it drove is gone, so only Scan is offered here.
        let other = model.filterShortcut
        let otherDefault = SettingsShortcut.filterDefault
        if stroke == other || stroke == otherDefault {
            shortcutError = "That shortcut is reserved for the other action."
        } else if SettingsShortcut(wireValue: stroke) == nil {
            shortcutError = "Use ⌘ with ⇧ or ⌥ and a letter or number."
        } else {
            stopRecording()
            model.setShortcuts(scan: stroke, filter: other)
        }
        return true
    }
}

/// Scope AppKit's local interception to the Settings window while the recorder is active.
private struct ShortcutCapture: NSViewRepresentable {
    let handleKey: (NSEvent) -> Bool
    let cancel: () -> Void

    func makeNSView(context: Context) -> CaptureView {
        CaptureView(frame: .zero)
    }

    func updateNSView(_ view: CaptureView, context: Context) {
        view.handleKey = handleKey
        view.cancel = cancel
    }

    static func dismantleNSView(_ view: CaptureView, coordinator: ()) {
        view.stopMonitoring()
    }

    final class CaptureView: NSView {
        var handleKey: ((NSEvent) -> Bool)?
        var cancel: (() -> Void)?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stopMonitoring()
            guard let window else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, self.window?.isKeyWindow == true, event.window === self.window else {
                    return event
                }
                return self.handleKey?(event) == true ? nil : event
            }
            NotificationCenter.default.addObserver(
                self, selector: #selector(windowResigned(_:)),
                name: NSWindow.didResignKeyNotification, object: window
            )
        }

        func stopMonitoring() {
            if let monitor {
                NSEvent.removeMonitor(monitor)
                self.monitor = nil
            }
            NotificationCenter.default.removeObserver(
                self, name: NSWindow.didResignKeyNotification, object: nil
            )
        }

        @objc private func windowResigned(_ notification: Notification) {
            cancel?()
        }
    }
}
