// Rules of the shelltown:// scheme: pure logic, without WebKit, tested by tests/host/unit.
// Principle: the path is never decoded. Only one alphabet is allowed, so %2e, %2f, ~, \ and hidden files
// are refused before even touching the disk.
import CryptoKit
import Darwin
import Foundation

enum ResourcePolicy {
    static let scheme = "shelltown"
    static let host = "app"
    static let indexDocument = "index.html"
    static let panelDocument = "panel-frame.html"
    static let maxPathBytes = 512
    static let maxDepth = 12
    static let maxFileBytes = 256 * 1024 * 1024

    enum Refusal: String, Error, Equatable {
        case wrongScheme, wrongHost, credentials, badMethod, badPath, unknownType, notFound, notRegularFile, tooLarge
        /// Request from an opaque origin (the isolated frame) for a file that is not its own.
        case opaqueOrigin
        /// File missing from the list compiled into the host, or whose fingerprint no longer matches.
        case notInManifest, tampered

        var httpStatus: Int {
            switch self {
            case .badMethod: return 405
            case .wrongScheme, .wrongHost, .credentials, .badPath: return 400
            case .opaqueOrigin, .notInManifest, .tampered: return 403
            default: return 404
            }
        }
    }

    /// Allowed types. An extension absent from this list is never served.
    static let mimeTypes: [String: String] = [
        "html": "text/html; charset=utf-8",
        "js": "text/javascript; charset=utf-8",
        "mjs": "text/javascript; charset=utf-8",
        "css": "text/css; charset=utf-8",
        "json": "application/json; charset=utf-8",
        "map": "application/json; charset=utf-8",
        "txt": "text/plain; charset=utf-8",
        "png": "image/png",
        "webp": "image/webp",
        "svg": "image/svg+xml",
        "woff2": "font/woff2",
        "wasm": "application/wasm",
        "bin": "application/octet-stream",
    ]

    // MARK: Request

    /// Validates the address and returns the relative path to serve, without reading the disk.
    static func relativePath(for url: URL, method: String?) -> Result<String, Refusal> {
        if let method, method != "GET" { return .failure(.badMethod) }
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return .failure(.badPath) }
        guard parts.scheme?.lowercased() == scheme else { return .failure(.wrongScheme) }
        guard parts.host?.lowercased() == host, parts.port == nil else { return .failure(.wrongHost) }
        guard parts.user == nil, parts.password == nil else { return .failure(.credentials) }
        return validate(encodedPath: parts.percentEncodedPath)
    }

    /// The path stays encoded: `%` is not part of the alphabet, so nothing is ever decoded twice.
    static func validate(encodedPath: String) -> Result<String, Refusal> {
        if encodedPath.isEmpty || encodedPath == "/" { return .success(indexDocument) }
        guard encodedPath.utf8.count <= maxPathBytes, encodedPath.utf8.first == UInt8(ascii: "/") else { return .failure(.badPath) }
        let segments = encodedPath.dropFirst().split(separator: "/", omittingEmptySubsequences: false)
        guard segments.count <= maxDepth else { return .failure(.badPath) }
        for segment in segments {
            guard let first = segment.utf8.first, first != UInt8(ascii: ".") else { return .failure(.badPath) }
            for byte in segment.utf8 where !isAllowed(byte) { return .failure(.badPath) }
        }
        let relative = String(encodedPath.dropFirst())
        guard mimeType(forRelativePath: relative) != nil else { return .failure(.unknownType) }
        return .success(relative)
    }

    private static func isAllowed(_ b: UInt8) -> Bool {
        switch b {
        case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "A")...UInt8(ascii: "Z"), UInt8(ascii: "0")...UInt8(ascii: "9"),
             UInt8(ascii: "."), UInt8(ascii: "_"), UInt8(ascii: "-"):
            return true
        default:
            return false
        }
    }

    static func mimeType(forRelativePath path: String) -> String? {
        guard let dot = path.lastIndex(of: "."), path[dot...].count > 1 else { return nil }
        return mimeTypes[String(path[path.index(after: dot)...]).lowercased()]
    }

    // MARK: Disk

    /// `root` must be canonical (see `canonicalRoot`). A symbolic link, even an internal one, is refused:
    /// the real path must be exactly the requested path.
    static func resolve(root: String, relative: String) -> Result<String, Refusal> {
        let candidate = root + "/" + relative
        var buffer = [CChar](repeating: 0, count: Int(PATH_MAX) + 1)
        guard realpath(candidate, &buffer) != nil else { return .failure(.notFound) }
        let real = String(cString: buffer)
        guard real == candidate else { return .failure(.badPath) }
        return .success(real)
    }

    static func canonicalRoot(_ path: String) -> String? {
        var buffer = [CChar](repeating: 0, count: Int(PATH_MAX) + 1)
        guard realpath(path, &buffer) != nil else { return nil }
        return String(cString: buffer)
    }

    /// Bounded read of an ordinary file. Called off the main thread.
    static func load(root: String, relative: String) -> Result<Data, Refusal> {
        let path: String
        switch resolve(root: root, relative: relative) {
        case .success(let p): path = p
        case .failure(let refusal): return .failure(refusal)
        }
        let fd = open(path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else { return .failure(.notFound) }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else { return .failure(.notRegularFile) }
        guard info.st_size <= Int64(maxFileBytes) else { return .failure(.tooLarge) }
        var data = Data(count: Int(info.st_size))
        var offset = 0
        let total = data.count
        let ok: Bool = data.withUnsafeMutableBytes { raw in
            guard let base = raw.baseAddress else { return true }
            while offset < total {
                let n = read(fd, base + offset, total - offset)
                if n < 0 {
                    if errno == EINTR { continue }
                    return false
                }
                if n == 0 { return false }
                offset += n
            }
            return true
        }
        return ok ? .success(data) : .failure(.notFound)
    }

    /// Expected fingerprint, in lowercase hexadecimal. The list comes from WebManifest, compiled into the signed host.
    static func matchesDigest(_ data: Data, sha256 expected: String) -> Bool {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() == expected
    }

    // MARK: Headers

    /// Policy of the main page. No eval, no remote code, no inline style. The only frame allowed is the panel frame.
    /// Trusted Types: innerHTML and the like throw an error. The only allowed policy creates worker addresses
    /// (web/src/core/worker-url.ts): `new Worker` needs it, and the simulation must run off the rendering thread.
    static let mainCSP = [
        "default-src 'none'",
        "script-src 'self'",
        "style-src 'self'",
        "img-src 'self'",
        "font-src 'self'",
        "connect-src 'self'",
        "worker-src 'self'",
        "frame-src \(scheme)://\(host)/\(panelDocument)",
        "base-uri 'none'",
        "form-action 'none'",
        "frame-ancestors 'none'",
        "require-trusted-types-for 'script'",
        "trusted-types shelltown-worker",
    ].joined(separator: "; ")

    /// Policy of the panel frame: no network, no frame, no form, DOM without an interpreted string.
    /// `sandbox allow-scripts` applies even if the page forgets the attribute: the origin stays opaque.
    /// In a document with an opaque origin, 'self' matches nothing (observed in WKWebView, macOS 27.2):
    /// the sources are therefore written out in full, limited to the folder of the built files.
    /// `img-src blob:`: the only way to display a conversation image, received as data from the page.
    static let panelCSP = [
        "default-src 'none'",
        "script-src \(scheme)://\(host)/assets/",
        "style-src \(scheme)://\(host)/assets/",
        "img-src blob:",
        "font-src \(scheme)://\(host)/assets/",
        "base-uri 'none'",
        "form-action 'none'",
        "frame-ancestors \(scheme)://\(host)",
        "require-trusted-types-for 'script'",
        "trusted-types 'none'",
        "sandbox allow-scripts",
    ].joined(separator: "; ")

    static func contentSecurityPolicy(forRelativePath path: String) -> String {
        path == panelDocument ? panelCSP : mainCSP
    }

    /// The panel frame has an opaque origin: its `type=module` scripts go out in CORS mode with `Origin: null`.
    /// The handler answers this origin only for the list of the frame's files, compiled into the host, and refuses the rest.
    /// These files contain no data. The parameter says whether the request passed this check.
    static func responseHeaders(relativePath path: String, mime: String, length: Int, opaqueOriginAllowed: Bool = false) -> [String: String] {
        var headers = [
            "Content-Type": mime,
            "Content-Length": String(length),
            "Content-Security-Policy": contentSecurityPolicy(forRelativePath: path),
            "X-Content-Type-Options": "nosniff",
            "Referrer-Policy": "no-referrer",
            "Cross-Origin-Opener-Policy": "same-origin",
            "Cross-Origin-Embedder-Policy": "require-corp",
            "Cross-Origin-Resource-Policy": "same-origin",
            "Permissions-Policy": "camera=(), microphone=(), geolocation=(), display-capture=(), usb=(), payment=()",
            "Cache-Control": "no-store",
        ]
        if opaqueOriginAllowed {
            headers["Access-Control-Allow-Origin"] = "null"
            headers["Vary"] = "Origin"
        }
        return headers
    }

    static func refusalHeaders() -> [String: String] {
        [
            "Content-Length": "0",
            "Content-Security-Policy": "default-src 'none'",
            "X-Content-Type-Options": "nosniff",
            "Cache-Control": "no-store",
        ]
    }
}
