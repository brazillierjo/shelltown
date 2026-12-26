// Which file drags reach the page. Pure logic, tested by tests/host/unit.
// The web view refuses every drag by default (a drop must never navigate, never hand the page a file it did not ask for). One
// exception: images dropped on a hosted Claude Code's terminal, which the page uploads and the engine attaches (decision 0032).
// The host lets a drag through only when it is made of local image files and nothing else; the page then decides where it lands
// (only the terminal takes it) and checks the types again, and the engine checks the bytes a third time.
import Foundation

enum DropPolicy {
    /// The four image types the page and the engine accept, by extension (the page also checks the MIME type it is given).
    static let imageExtensions: Set<String> = ["png", "jpg", "jpeg", "webp", "gif"]
    /// The engine takes at most this many attachments in one message.
    static let maxFiles = 10

    /// True when every dragged item is a local image file, 1 to `maxFiles` of them. A folder or a package (even named `x.png`), a
    /// symbolic link, a link, text or any other file refuses the whole drag. `isPlainFile` reads the file system (replaced in tests).
    static func accepts(_ urls: [URL], isPlainFile: (URL) -> Bool = DropPolicy.isPlainFile) -> Bool {
        guard !urls.isEmpty, urls.count <= maxFiles else { return false }
        return urls.allSatisfy { url in
            url.isFileURL && !url.hasDirectoryPath && imageExtensions.contains(url.pathExtension.lowercased()) && isPlainFile(url)
        }
    }

    /// A regular file itself, not a symbolic link to something else, not a folder or a package.
    static func isPlainFile(_ url: URL) -> Bool {
        guard let v = try? url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .isPackageKey]) else { return false }
        return v.isRegularFile == true && v.isSymbolicLink != true && v.isPackage != true
    }
}
