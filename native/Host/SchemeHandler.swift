// Serves shelltown://app/ from Contents/Resources/web. The rules are in ResourcePolicy.
//
// WebKit calls these methods on the main thread and throws an exception if a stopped task is answered
// (WKURLSchemeTask.h). Reading therefore happens elsewhere, and every reply goes back through `active` on the main thread.
import Foundation
import WebKit

final class SchemeHandler: NSObject, WKURLSchemeHandler {
    private let root: String?
    private var active = Set<ObjectIdentifier>()
    private let io = DispatchQueue(label: "app.shelltown.host.resources", qos: .userInitiated)
    private(set) var refusedCount = 0
    #if SHELLTOWN_TEST_BUILD
    /// Test build: what the handler saw go by, to check the origin and the statuses.
    private(set) var testRequests = [[String: String]]()
    private(set) var testRefusals = [String]()
    #endif

    init(rootPath: String) {
        root = ResourcePolicy.canonicalRoot(rootPath)
    }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        let id = ObjectIdentifier(task)
        active.insert(id)
        guard let url = task.request.url else {
            respond(task, id: id, refusal: .badPath, url: Product.startURL)
            return
        }
        guard let root else {
            respond(task, id: id, refusal: .notFound, url: url)
            return
        }
        let origin = task.request.value(forHTTPHeaderField: "Origin")
        #if SHELLTOWN_TEST_BUILD
        if testRequests.count < 400 {
            testRequests.append(["url": url.absoluteString, "origin": origin ?? "(aucune)", "method": task.request.httpMethod ?? "",
                                 "headers": (task.request.allHTTPHeaderFields ?? [:]).keys.sorted().joined(separator: ",")])
        }
        #endif
        switch ResourcePolicy.relativePath(for: url, method: task.request.httpMethod) {
        case .failure(let refusal):
            respond(task, id: id, refusal: refusal, url: url)
        case .success(let relative):
            // An opaque origin only receives the files of the isolated frame.
            let opaque = origin == "null"
            guard !opaque || WebManifest.panelFrameFiles.contains(relative) else {
                respond(task, id: id, refusal: .opaqueOrigin, url: url)
                return
            }
            // Only the files present at build time, with exactly the same content.
            guard let expected = WebManifest.sha256[relative] else {
                respond(task, id: id, refusal: .notInManifest, url: url)
                return
            }
            io.async { [weak self] in
                var loaded = ResourcePolicy.load(root: root, relative: relative)
                if case .success(let data) = loaded, !ResourcePolicy.matchesDigest(data, sha256: expected) {
                    loaded = .failure(.tampered)
                }
                DispatchQueue.main.async {
                    guard let self else { return }
                    switch loaded {
                    case .failure(let refusal):
                        self.respond(task, id: id, refusal: refusal, url: url)
                    case .success(let data):
                        self.respond(task, id: id, data: data, relative: relative, opaque: opaque, url: url)
                    }
                }
            }
        }
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {
        active.remove(ObjectIdentifier(task))
    }

    private func respond(_ task: WKURLSchemeTask, id: ObjectIdentifier, data: Data, relative: String, opaque: Bool, url: URL) {
        guard active.remove(id) != nil else { return }
        let mime = ResourcePolicy.mimeType(forRelativePath: relative) ?? "application/octet-stream"
        let headers = ResourcePolicy.responseHeaders(relativePath: relative, mime: mime, length: data.count, opaqueOriginAllowed: opaque)
        guard let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers) else {
            task.didFailWithError(URLError(.unknown))
            return
        }
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    private func respond(_ task: WKURLSchemeTask, id: ObjectIdentifier, refusal: ResourcePolicy.Refusal, url: URL) {
        guard active.remove(id) != nil else { return }
        refusedCount += 1
        hostLog.notice("resource refused: \(refusal.rawValue, privacy: .public)")
        #if SHELLTOWN_TEST_BUILD
        testRefusals.append(refusal.rawValue)
        #endif
        guard let response = HTTPURLResponse(url: url, statusCode: refusal.httpStatus, httpVersion: "HTTP/1.1",
                                             headerFields: ResourcePolicy.refusalHeaders()) else {
            task.didFailWithError(URLError(.unknown))
            return
        }
        task.didReceive(response)
        task.didFinish()
    }
}
