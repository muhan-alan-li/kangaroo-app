import AppKit
import Combine
import Sparkle

@MainActor
final class UpdateController: NSObject, NSApplicationDelegate, ObservableObject, SPUUpdaterDelegate {
    weak var model: AppModel?
    @Published private(set) var canCheckForUpdates = true

    private let bundle = Bundle.main
    private let defaults = UserDefaults.standard
    private let attemptKey = "KangarooPendingUpdate"
    private var controller: SPUStandardUpdaterController?
    private var installationPending = false
    private var replacingManually = false
    private var waitingToTerminate = false
    private var downloadURL: URL?

    var isConfigured: Bool {
        bundle.object(forInfoDictionaryKey: "SUFeedURL") != nil
    }

    private var build: String? {
        bundle.object(forInfoDictionaryKey: "CFBundleVersion") as? String
    }

    func checkForUpdates() {
        if let attempt = defaults.dictionary(forKey: attemptKey),
           attempt["build"] as? String == build,
           let address = attempt["url"] as? String,
           let url = manualDownloadURL(URL(string: address)) {
            if offerManualUpdate(url, message: "The previous installation did not finish.") { return }
        }
        defaults.removeObject(forKey: attemptKey)
        downloadURL = nil
        if controller == nil {
            let controller = SPUStandardUpdaterController(
                startingUpdater: false, updaterDelegate: self, userDriverDelegate: nil
            )
            controller.startUpdater()
            controller.updater.publisher(for: \.canCheckForUpdates).assign(to: &$canCheckForUpdates)
            self.controller = controller
        }
        controller?.checkForUpdates(nil)
    }

    func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
        // Release builds require Sparkle to authenticate the feed before accepting an item.
        downloadURL = manualDownloadURL(item.fileURL)
    }

    func updater(_ updater: SPUUpdater, willExtractUpdate item: SUAppcastItem) {
        // Sparkle may install on a normal quit once extraction has started.
        installationPending = true
    }

    func updater(_ updater: SPUUpdater, willInstallUpdate item: SUAppcastItem) {
        installationPending = true
        rememberDownloadForRetry()
    }

    func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: Error?) {
        guard let error = error as NSError? else { return }
        installationPending = false
        model?.cancelUpdateHandoff()

        // Signature, validation and network failures keep Sparkle's standard error message.
        // Offer the signed-feed download only for failures of the local installer.
        if isLocalInstallationFailure(error) {
            rememberDownloadForRetry()
        } else {
            defaults.removeObject(forKey: attemptKey)
        }
    }

    private func rememberDownloadForRetry() {
        if let build, let downloadURL {
            defaults.set(["build": build, "url": downloadURL.absoluteString], forKey: attemptKey)
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard installationPending || replacingManually else { return .terminateNow }
        guard !waitingToTerminate else { return .terminateLater }
        waitingToTerminate = true
        Task {
            do {
                // The model suspends reconnects before asking the helper to drain and exit.
                guard let model else { throw AppModel.UpdateHandoffError.unavailable }
                try await model.prepareForUpdate()
                sender.reply(toApplicationShouldTerminate: true)
            } catch {
                model?.cancelUpdateHandoff()
                waitingToTerminate = false
                sender.reply(toApplicationShouldTerminate: false)
                let alert = NSAlert(error: error)
                alert.messageText = "Kangaroo could not stop its helper"
                alert.runModal()
            }
        }
        return .terminateLater
    }

    private func isLocalInstallationFailure(_ error: NSError) -> Bool {
        guard error.domain == SUSparkleErrorDomain, let value = Int32(exactly: error.code),
              let code = SUError(rawValue: value) else { return false }
        switch code {
        case .fileCopyFailure, .authenticationFailure, .installationWriteNoPermissionError:
            return true
        case .installationError:
            if let underlying = error.userInfo[NSUnderlyingErrorKey] as? NSError,
               underlying.domain == SUSparkleErrorDomain {
                return isLocalInstallationFailure(underlying)
            }
            return true
        default:
            return false
        }
    }

    private func manualDownloadURL(_ url: URL?) -> URL? {
        guard let url, url.scheme?.lowercased() == "https", url.host != nil,
              url.pathExtension.lowercased() == "dmg",
              bundle.object(forInfoDictionaryKey: "SURequireSignedFeed") as? Bool == true else { return nil }
        return url
    }

    private func offerManualUpdate(_ url: URL, message: String) -> Bool {
        let alert = NSAlert()
        alert.messageText = "Download the Kangaroo update?"
        alert.informativeText = "\(message) Open the download, quit Kangaroo, then drag the new app to Applications and choose Replace. Your profile and postings are kept."
        alert.addButton(withTitle: "Download DMG")
        alert.addButton(withTitle: "Check Again")
        alert.addButton(withTitle: "Cancel")
        switch alert.runModal() {
        case .alertFirstButtonReturn:
            if NSWorkspace.shared.open(url) {
                replacingManually = true
            } else {
                let failure = NSAlert()
                failure.messageText = "Kangaroo could not open the update download"
                failure.runModal()
            }
            return true
        case .alertSecondButtonReturn:
            return false
        default:
            return true
        }
    }
}
