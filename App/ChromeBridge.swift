import Darwin
import Foundation
import Network

@MainActor
final class ChromeBridge {
    private let maxPeers = 16
    private var listener: NWListener?
    private var lock: Int32 = -1
    private var peers: [UUID: NWConnection] = [:]
    var receive: ((UUID, [String: Any]) -> Void)?
    var disconnected: ((UUID) -> Void)?
    var failed: ((Error) -> Void)?

    func start() throws {
        try FileManager.default.createDirectory(at: ChromeWire.directory, withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
        var info = stat()
        guard lstat(ChromeWire.directory.path(percentEncoded: false), &info) == 0,
              info.st_uid == getuid(), info.st_mode & S_IFMT == S_IFDIR, info.st_mode & 0o077 == 0 else {
            throw AnnaError.message("Anna’s Chrome socket directory must be private to this user.")
        }

        let lockPath = ChromeWire.directory.appending(path: "lock").path(percentEncoded: false)
        let lockDescriptor = open(lockPath, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW, 0o600)
        guard lockDescriptor >= 0 else { throw AnnaError.message("Could not open Anna’s Chrome socket lock.") }
        guard flock(lockDescriptor, LOCK_EX | LOCK_NB) == 0 else {
            close(lockDescriptor)
            throw AnnaError.message("Another Anna instance owns the Chrome connection.")
        }

        lock = lockDescriptor
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .unix(path: ChromeWire.socket)
        do {
            if unlink(ChromeWire.socket) != 0 && errno != ENOENT {
                throw AnnaError.message("Could not clear Anna’s old Chrome socket.")
            }
            let listener = try NWListener(using: parameters)
            self.listener = listener
            listener.newConnectionHandler = { [weak self] connection in
                Task { @MainActor in
                    guard let self else { connection.cancel(); return }
                    self.attach(connection)
                }
            }
            listener.stateUpdateHandler = { [weak self] state in
                guard case .failed(let error) = state else { return }

                Task { @MainActor in self?.listenerFailed(error) }
            }
            listener.start(queue: .main)
        } catch {
            stop()
            throw error
        }
    }

    private func listenerFailed(_ error: NWError) {
        stop()
        failed?(error)
    }

    func stop() {
        listener?.stateUpdateHandler = nil
        listener?.cancel()
        listener = nil
        for connection in peers.values { connection.cancel() }
        peers.removeAll()
        if lock >= 0 {
            unlink(ChromeWire.socket)
            close(lock)
            lock = -1
        }
    }

    func send(_ type: String, id: UUID) throws {
        guard !peers.isEmpty else {
            throw AnnaError.message("Chrome companion is disconnected. Load or reload Anna in chrome://extensions.")
        }

        let data = ChromeWire.frame(try JSONEncoder().encode(ChromeWire.Command(type: type, id: id)))
        for (peer, connection) in peers {
            connection.send(content: data, completion: .contentProcessed { error in
                if error != nil { Task { @MainActor in self.remove(peer) } }
            })
        }
    }

    private func attach(_ connection: NWConnection) {
        guard listener != nil, peers.count < maxPeers else {
            connection.cancel()
            return
        }

        let peer = UUID()
        peers[peer] = connection
        connection.start(queue: .main)
        readHeader(connection, peer: peer)
    }

    private func readHeader(_ connection: NWConnection, peer: UUID) {
        connection.receive(
            minimumIncompleteLength: ChromeWire.headerBytes, maximumLength: ChromeWire.headerBytes
        ) { [weak self] header, _, _, _ in
            Task { @MainActor in self?.handleHeader(header, connection: connection, peer: peer) }
        }
    }

    private func handleHeader(_ header: Data?, connection: NWConnection, peer: UUID) {
        guard peers[peer] != nil else { return }
        guard let header, let length = ChromeWire.length(of: header) else {
            remove(peer)
            return
        }

        readMessage(connection, peer: peer, length: length)
    }

    private func readMessage(_ connection: NWConnection, peer: UUID, length: Int) {
        connection.receive(minimumIncompleteLength: length, maximumLength: length) { [weak self] bytes, _, _, _ in
            Task { @MainActor in self?.handleMessage(bytes, connection: connection, peer: peer, length: length) }
        }
    }

    private func handleMessage(_ bytes: Data?, connection: NWConnection, peer: UUID, length: Int) {
        guard peers[peer] != nil else { return }
        guard let bytes, bytes.count == length,
              let payload = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any] else {
            remove(peer)
            return
        }

        receive?(peer, payload)
        readHeader(connection, peer: peer)
    }

    private func remove(_ peer: UUID) {
        guard let connection = peers.removeValue(forKey: peer) else { return }

        connection.cancel()
        disconnected?(peer)
    }
}
