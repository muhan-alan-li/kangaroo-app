import Foundation

struct Workspace {
    let root: URL
    let socketPath: String
    let server: URL?

    private enum EnvironmentVariable {
        static let root = "KANGAROO_ROOT"
        static let socketPath = "KANGAROO_SOCKET_PATH"
    }

    static func current() throws -> Workspace {
        let environment = ProcessInfo.processInfo.environment
        let files = FileManager.default
        let bundle = Bundle.main
        let cwd = URL(fileURLWithPath: files.currentDirectoryPath, isDirectory: true)
        func hasConfig(_ directory: URL) -> Bool {
            files.fileExists(atPath: directory.appendingPathComponent("data/config/sources.yaml").path)
        }
        let root: URL
        if let override = environment[EnvironmentVariable.root] {
            root = URL(fileURLWithPath: override, isDirectory: true)
        } else if hasConfig(cwd) {
            root = cwd
        } else if hasConfig(cwd.deletingLastPathComponent()) {
            root = cwd.deletingLastPathComponent()
        } else {
            root = try files.url(
                for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
            ).appendingPathComponent("Kangaroo", isDirectory: true)
            let config = root.appendingPathComponent("data/config", isDirectory: true)
            if let seed = bundle.resourceURL?.appendingPathComponent("config"),
               files.fileExists(atPath: seed.path), !files.fileExists(atPath: config.path) {
                try files.createDirectory(at: config.deletingLastPathComponent(), withIntermediateDirectories: true)
                do {
                    try files.copyItem(at: seed, to: config)
                } catch CocoaError.fileWriteFileExists {
                    // Another launch installed the same defaults.
                }
            }
        }

        let socketPath: String
        if let override = environment[EnvironmentVariable.socketPath] {
            socketPath = URL(fileURLWithPath: override).standardizedFileURL.path
        } else {
            socketPath = root.appendingPathComponent("data/state/kangaroo.sock").path
        }
        let candidates = [
            bundle.bundleURL.appendingPathComponent("Contents/Helpers/KangarooHelper.app/Contents/MacOS/kangaroo-server"),
            root.appendingPathComponent("server/target/debug/kangaroo-server"),
            root.appendingPathComponent("target/debug/kangaroo-server"),
        ]
        return Workspace(root: root, socketPath: socketPath, server: candidates.first {
            files.isExecutableFile(atPath: $0.path)
        })
    }

    func launchServer() throws -> Process {
        guard let server else { throw CocoaError(.fileNoSuchFile) }
        let process = Process()
        process.executableURL = server
        process.currentDirectoryURL = root
        var environment = ProcessInfo.processInfo.environment
        environment[EnvironmentVariable.root] = root.path
        environment[EnvironmentVariable.socketPath] = socketPath
        process.environment = environment
        try process.run()
        return process
    }
}
