import Foundation
import SwiftUI

enum ConnectionState: Equatable {
    case connecting
    case connected
    case disconnected(String)
}

enum SaveStatus: Equatable {
    case idle
    case saving
    case saved
    case failed(String)
}

@MainActor
final class AppModel: ObservableObject {
    @Published private(set) var connection: ConnectionState = .connecting
    @Published private(set) var snapshot: DashboardSnapshot?
    @Published private(set) var scanState: ScanState = .idle
    @Published private(set) var postingDetail: PostingDetail?
    @Published var message: String?
    @Published private(set) var setupRequired = false
    @Published private(set) var resumeText: String?
    @Published private(set) var profileSave: SaveStatus = .idle
    @Published private(set) var inferenceModels: [InferenceModel] = []
    @Published private(set) var catalogStatus: SaveStatus = .idle
    @Published private(set) var providerSave: SaveStatus = .idle
    @Published private(set) var inferenceCheck: SaveStatus = .idle
    @Published private(set) var appearance: AppAppearance = .system
    @Published private(set) var scanShortcut = "cmd-r"
    @Published private(set) var filterShortcut = "cmd-f"

    var inferenceAvailable: Bool { snapshot?.supportsInference == true }

    private var updateHandoff = false
    private var updateReady = false
    private var updateWaiter: CheckedContinuation<Void, Error>?
    private var workspace: Workspace?
    private var client: ServerConnection?
    private var retry: Task<Void, Never>?
    private var attemptedLaunch = false
    private var serverProcess: Process?
    private var connectionID = UUID()
    private var detailID: String?
    private var requestedResume = false
    private var tintOverride: AppAppearance?
    private var catalogRequestID: String?
    private var catalogTimeout: Task<Void, Never>?
    private var inferenceSaveID: String?
    private var inferenceCheckID: String?
    private var inferenceCheckTimeout: Task<Void, Never>?
    private var pendingPreferences: [String: JSONValue] = [:]

    init(arguments: [String] = ProcessInfo.processInfo.arguments) {
        if let raw = arguments.drop(while: { $0 != "--tint" }).dropFirst().first,
           let value = AppAppearance(rawValue: raw), value != .system {
            tintOverride = value
            appearance = value
        }
    }

    func start(in override: Workspace? = nil) {
        guard workspace == nil, client == nil else { return }
        do {
            workspace = try override ?? Workspace.current()
            connect()
        } catch {
            connection = .disconnected(error.localizedDescription)
        }
    }

    private func connect() {
        guard !updateHandoff, let workspace else { return }
        connection = .connecting
        let id = UUID()
        connectionID = id
        let client = ServerConnection(path: workspace.socketPath) { [weak self] update in
            DispatchQueue.main.async { [weak self] in
                guard let self, self.connectionID == id else { return }
                self.receive(update)
            }
        }
        self.client = client
        client.start()
    }

    private func receive(_ update: ServerConnection.Update) {
        switch update {
        case .ready:
            attemptedLaunch = true
            connection = .connected
            send("Snapshot")
            if detailID != nil { reloadDetail() }
            if requestedResume { send("LoadResume") }
        case let .closed(reason):
            client = nil
            connection = .disconnected(reason)
            pendingPreferences.removeAll()
            if profileSave == .saving { profileSave = .failed("Connection lost while saving.") }
            if inferenceSaveID != nil {
                inferenceSaveID = nil
                providerSave = .failed("Connection lost while saving.")
            }
            if inferenceCheckID != nil {
                clearInferenceCheck()
                inferenceCheck = .failed("Connection lost while testing.")
            }
            if catalogRequestID != nil {
                finishCatalogRequest()
                catalogStatus = .failed("Connection lost while loading models.")
            }
            if updateHandoff {
                if let waiter = updateWaiter {
                    updateWaiter = nil
                    if updateReady { waiter.resume() }
                    else { updateHandoff = false; attemptedLaunch = false; waiter.resume(throwing: UpdateHandoffError.connectionLost(reason)) }
                }
                if updateHandoff { return }
            }
            if !attemptedLaunch || (serverProcess != nil && serverProcess?.isRunning == false) {
                attemptedLaunch = true
                if serverProcess?.isRunning != true, let workspace, workspace.server != nil {
                    do {
                        serverProcess = try workspace.launchServer()
                    } catch {
                        connection = .disconnected(error.localizedDescription)
                    }
                }
            }
            retry?.cancel()
            retry = Task { [weak self] in
                try? await Task.sleep(for: .seconds(2))
                guard !Task.isCancelled else { return }
                self?.connect()
            }
        case let .message(data):
            do {
                let frame = try JSONDecoder().decode(EventEnvelope.self, from: data)
                if frame.type == "event" { apply(frame.event) }
            } catch {
                // Keep an older client connected if a future frame has a changed shape.
                message = "Kangaroo received an unreadable update from the server."
            }
        }
    }

    private func apply(_ event: EventEnvelope.Event) {
        switch event {
        case .updateReady:
            if updateHandoff {
                updateReady = true
                send("ConfirmUpdateReady")
            }
        case let .dashboard(value):
            snapshot = value
            scanState = value.scanState
            if value.profile?.isComplete != true { setupRequired = true }
            for (key, pending) in pendingPreferences where value.settings[key] == pending {
                pendingPreferences[key] = nil
            }
            let tint = pendingPreferences["tint"] ?? value.settings["tint"]
            appearance = tintOverride ?? tint?.stringValue.flatMap(AppAppearance.init(rawValue:)) ?? .system
            let keys = (pendingPreferences["shortcuts"] ?? value.settings["shortcuts"])?.arrayValue
            let shortcuts = SettingsShortcut.validatedPair(
                scan: keys?.first?.stringValue ?? "cmd-r",
                filter: keys?.dropFirst().first?.stringValue ?? "cmd-f"
            )
            scanShortcut = shortcuts.scan
            filterShortcut = shortcuts.filter
            reloadDetail()
        case let .postingDetail(detail):
            if detailID == detail.row.id { postingDetail = detail }
        case let .scanStatus(value):
            scanState = value
        case let .briefUpdated(update):
            switch update.state {
            case "ok": message = "Brief written."
            case "skipped": message = "That posting already has a brief."
            default: message = "The brief could not be generated. Open the posting for details."
            }
            if update.postingId == detailID { reloadDetail() }
        case let .resume(value):
            resumeText = value.text
        case let .profileSaved(outcome):
            guard profileSave == .saving else { return }
            if outcome.ok {
                profileSave = .saved
                setupRequired = false
                if requestedResume { send("LoadResume") }
            } else {
                profileSave = .failed(outcome.message ?? "Could not save the profile.")
            }
        case let .inferenceModels(result):
            guard result.requestID == catalogRequestID else { return }
            finishCatalogRequest()
            inferenceModels = result.models
            catalogStatus = result.error.map(SaveStatus.failed) ?? .saved
        case let .inferenceChecked(outcome):
            guard outcome.requestID == inferenceCheckID else { return }
            clearInferenceCheck()
            inferenceCheck = outcome.error.map(SaveStatus.failed) ?? .saved
        case let .inferenceSaved(outcome):
            guard outcome.requestID == inferenceSaveID else { return }
            inferenceSaveID = nil
            providerSave = outcome.error.map(SaveStatus.failed) ?? .saved
        case let .error(failure):
            if failure.source != "profile" || profileSave != .saving { message = failure.message }
        case .unsupported: break
        }
    }

    @discardableResult private func send(_ command: String) -> Bool {
        send(command, payload: Optional<JSONValue>.none)
    }

    @discardableResult private func send<Payload: Encodable>(_ command: String, payload: Payload?) -> Bool {
        guard !updateHandoff || ["PrepareUpdate", "CancelUpdate", "ConfirmUpdateReady"].contains(command),
              let client, connection == .connected else { return false }
        do {
            var message = try JSONEncoder().encode(CommandEnvelope(name: command, payload: payload))
            message.append(10)
            client.send(message)
            return true
        } catch {
            message = "Could not encode the request."
            return false
        }
    }

    enum UpdateHandoffError: LocalizedError {
        case unavailable
        case connectionLost(String)
        var errorDescription: String? {
            switch self {
            case .unavailable: return "The helper is not connected."
            case let .connectionLost(reason): return "The helper disconnected before the update was ready: \(reason)"
            }
        }
    }

    /// Stop accepting work, finish queued jobs and wait until the helper exits.
    func prepareForUpdate() async throws {
        guard !updateHandoff, client != nil, connection == .connected else { throw UpdateHandoffError.unavailable }
        updateHandoff = true
        updateReady = false
        retry?.cancel()
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                updateWaiter = continuation
                if !send("PrepareUpdate") {
                    updateWaiter = nil
                    updateHandoff = false
                    continuation.resume(throwing: UpdateHandoffError.unavailable)
                }
            }
        } onCancel: {
            Task { @MainActor [weak self] in self?.cancelUpdateHandoff() }
        }
    }

    /// Resume service if the updater declines or cancels the installation.
    func cancelUpdateHandoff() {
        guard updateHandoff else { return }
        if !updateReady { send("CancelUpdate") }
        updateHandoff = false
        updateReady = false
        attemptedLaunch = false
        if let waiter = updateWaiter { updateWaiter = nil; waiter.resume(throwing: CancellationError()) }
        if client == nil {
            attemptedLaunch = false
            connect()
        }
    }

    func scan() {
        if send("Scan", payload: ["mode": "Quick"]) { message = nil }
    }
    func cancelScan() { send("CancelScan") }
    func requestDetail(_ id: String) {
        guard detailID != id else { return }
        detailID = id
        postingDetail = nil
        reloadDetail()
    }
    func clearDetail() { detailID = nil; postingDetail = nil }
    private func reloadDetail() {
        if let detailID { send("PostingDetail", payload: ["posting_id": detailID]) }
    }
    func makeBrief(_ id: String) {
        if send("MakeBrief", payload: ["posting_id": id]) { message = "Generating brief…" }
    }
    func makeBriefs(_ ids: [String]) {
        if send("MakeBriefs", payload: ["posting_ids": ids]) { message = "Generating briefs…" }
    }
    func apply(_ id: String) { send("Apply", payload: ["posting_id": id]) }
    func unapply(_ id: String) { send("Unapply", payload: ["posting_ids": [id]]) }
    func refresh() {
        if connection == .connected { send("Snapshot") }
        else if workspace == nil { start() }
        else if client == nil {
            retry?.cancel()
            attemptedLaunch = false
            connect()
        }
    }

    func walkThroughSetup() {
        profileSave = .idle
        setupRequired = true
    }

    func loadResume() {
        requestedResume = true
        send("LoadResume")
    }

    func saveProfile(_ profile: Profile, resumeText: String?) {
        guard profileSave != .saving else { return }
        struct Payload: Encodable {
            let profile: Profile
            let resumeText: String?
            enum CodingKeys: String, CodingKey { case profile, resumeText = "resume_text" }
        }
        profileSave = send("SaveProfile", payload: Payload(profile: profile, resumeText: resumeText))
            ? .saving : .failed("The Kangaroo server is unavailable.")
    }

    private struct InferenceRequest: Encodable {
        let requestID: String
        let settings: InferenceSettings
        let key: String

        private enum CodingKeys: String, CodingKey { case requestID = "request_id", settings, key }
    }

    private func finishCatalogRequest() {
        catalogTimeout?.cancel()
        catalogTimeout = nil
        catalogRequestID = nil
    }

    func resetInferenceDraft() {
        finishCatalogRequest()
        clearInferenceCheck()
        inferenceModels = []
        catalogStatus = .idle
        if inferenceSaveID == nil { providerSave = .idle }
    }

    func loadInferenceModels(_ settings: InferenceSettings, key: String) {
        resetInferenceDraft()
        guard inferenceAvailable else {
            catalogStatus = .failed(Self.inferenceUnavailableMessage)
            return
        }
        let id = UUID().uuidString
        if send("ListInferenceModels", payload: InferenceRequest(requestID: id, settings: settings, key: key)) {
            catalogRequestID = id
            catalogStatus = .saving
            catalogTimeout = Task { [weak self] in
                // The helper allows up to 30 seconds for provider requests.
                do { try await Task.sleep(for: .seconds(35)) } catch { return }
                guard let self, self.catalogRequestID == id else { return }
                self.finishCatalogRequest()
                self.catalogStatus = .failed("The Kangaroo helper didn’t reply. Try loading the models again.")
            }
        } else {
            catalogStatus = .failed("The Kangaroo server is unavailable.")
        }
    }

    func clearInferenceCheck() {
        inferenceCheckTimeout?.cancel()
        inferenceCheckTimeout = nil
        inferenceCheckID = nil
        inferenceCheck = .idle
    }

    func checkInference(_ settings: InferenceSettings, key: String) {
        guard inferenceAvailable, inferenceCheckID == nil else { return }
        let id = UUID().uuidString
        if send("CheckInference", payload: InferenceRequest(requestID: id, settings: settings, key: key)) {
            inferenceCheckID = id
            inferenceCheck = .saving
            inferenceCheckTimeout = Task { [weak self] in
                do { try await Task.sleep(for: .seconds(35)) } catch { return }
                guard let self, self.inferenceCheckID == id else { return }
                self.clearInferenceCheck()
                self.inferenceCheck = .failed("The Kangaroo helper didn’t reply. Try testing the connection again.")
            }
        } else { inferenceCheck = .failed("The Kangaroo server is unavailable.") }
    }

    func saveInference(_ settings: InferenceSettings, key: String) {
        guard inferenceSaveID == nil else { return }
        guard inferenceAvailable else {
            providerSave = .failed(Self.inferenceUnavailableMessage)
            return
        }
        let id = UUID().uuidString
        if send("SaveInference", payload: InferenceRequest(requestID: id, settings: settings, key: key)) {
            inferenceSaveID = id
            providerSave = .saving
        } else {
            providerSave = .failed("The Kangaroo server is unavailable.")
        }
    }

    static let inferenceUnavailableMessage =
        "Quit the Kangaroo helper from its menu-bar icon, then reopen Kangaroo to start the updated helper."

    func setAppearance(_ value: AppAppearance) {
        guard savePreferences(["tint": .string(value.rawValue)]) else { return }
        tintOverride = nil
        appearance = value
    }

    func setShortcuts(scan: String, filter: String) {
        let shortcuts = SettingsShortcut.validatedPair(scan: scan, filter: filter)
        guard savePreferences(["shortcuts": .array([.string(shortcuts.scan), .string(shortcuts.filter)])]) else { return }
        scanShortcut = shortcuts.scan
        filterShortcut = shortcuts.filter
    }

    private func savePreferences(_ values: [String: JSONValue]) -> Bool {
        if send("SaveSettings", payload: ["settings": ["values": values]]) {
            pendingPreferences.merge(values) { _, new in new }
            return true
        }
        message = "The Kangaroo server is unavailable."
        return false
    }
}
