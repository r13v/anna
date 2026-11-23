import Darwin
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("Anna Chrome host: \(message)\n".utf8))
    exit(EXIT_FAILURE)
}

signal(SIGPIPE, SIG_IGN)
let socketDescriptor = socket(AF_UNIX, SOCK_STREAM, 0)
guard socketDescriptor >= 0 else { fail("Could not create the Unix socket.") }
var address = sockaddr_un()
address.sun_family = sa_family_t(AF_UNIX)
let path = Array(ChromeWire.socket.utf8CString)
let capacity = MemoryLayout.size(ofValue: address.sun_path)
guard path.count <= capacity else { fail("The Unix socket path is too long.") }
withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.map(UInt8.init(bitPattern:))) }
address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
let size = socklen_t(address.sun_len)
let connected = withUnsafePointer(to: &address) {
    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(socketDescriptor, $0, size) }
}
guard connected == 0 else { fail("Open Anna and try again.") }

func relay(from source: Int32, to destination: Int32) {
    var bytes = [UInt8](repeating: 0, count: 32 * 1024)
    while true {
        let count = read(source, &bytes, bytes.count)
        if count < 0 && errno == EINTR { continue }
        if count <= 0 { exit(count == 0 ? EXIT_SUCCESS : EXIT_FAILURE) }
        var offset = 0
        while offset < count {
            let written = bytes.withUnsafeBytes {
                write(destination, $0.baseAddress!.advanced(by: offset), count - offset)
            }
            if written < 0 && errno == EINTR { continue }
            guard written > 0 else { exit(EXIT_FAILURE) }
            offset += written
        }
    }
}

DispatchQueue.global().async { relay(from: STDIN_FILENO, to: socketDescriptor) }
relay(from: socketDescriptor, to: STDOUT_FILENO)
