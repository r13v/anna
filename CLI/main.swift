import Foundation

let arguments = CommandLine.arguments
if arguments.count == 2 && ["--help", "-h"].contains(arguments[1]) {
    print("Usage: anna get <export-id>")
    exit(EXIT_SUCCESS)
}
guard arguments.count == 3, arguments[1] == "get", let id = ExportID(argument: arguments[2]) else {
    FileHandle.standardError.write(Data("Usage: anna get <export-id>\n".utf8))
    exit(EXIT_FAILURE)
}
do {
    print(try ReviewStore.standard.get(id), terminator: "")
} catch {
    FileHandle.standardError.write(Data("anna: \(error.localizedDescription)\n".utf8))
    exit(EXIT_FAILURE)
}
