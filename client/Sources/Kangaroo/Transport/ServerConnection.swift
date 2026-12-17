import Foundation
import Network

/// The Rust server sends one UTF-8 JSON message per newline. Network.framework
/// owns the socket while this queue owns partial frames and delivery order.
final class ServerConnection {
    enum Update {
        case ready
        case message(Data)
        case closed(String)
    }

    private let socket: NWConnection
    private let queue = DispatchQueue(label: "kangaroo.socket")
    private let notify: (Update) -> Void
    private var bytes = Data()
    private var closed = false

    init(path: String, notify: @escaping (Update) -> Void) {
        socket = NWConnection(to: .unix(path: path), using: .tcp)
        self.notify = notify
    }

    func start() {
        socket.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                self.notify(.ready)
                self.receive()
            case let .waiting(error), let .failed(error):
                self.finish(error.localizedDescription)
            case .cancelled:
                self.finish("The connection closed.")
            default: break
            }
        }
        socket.start(queue: queue)
    }

    func send(_ message: Data) {
        socket.send(content: message, completion: .contentProcessed { [weak self] error in
            if let error { self?.finish(error.localizedDescription) }
        })
    }

    private func receive() {
        socket.receive(minimumIncompleteLength: 1, maximumLength: 65_536) { [weak self] data, _, ended, error in
            guard let self, !self.closed else { return }
            let previousCount = self.bytes.count
            if let data { self.bytes.append(data) }
            var consumed = self.bytes.startIndex
            var searchFrom = self.bytes.index(consumed, offsetBy: previousCount)
            while let newline = self.bytes[searchFrom...].firstIndex(of: 10) {
                if newline > consumed { self.notify(.message(Data(self.bytes[consumed..<newline]))) }
                consumed = self.bytes.index(after: newline)
                searchFrom = consumed
            }
            self.bytes.removeSubrange(..<consumed)

            if let error { self.finish(error.localizedDescription) }
            else if ended { self.finish("The server closed the connection.") }
            else { self.receive() }
        }
    }

    private func finish(_ reason: String) {
        guard !closed else { return }
        closed = true
        socket.cancel()
        notify(.closed(reason))
    }

    deinit { socket.cancel() }
}
