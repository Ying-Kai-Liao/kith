import Foundation
import WebKit

/// The page one web view shows: its bytes (UTF-8) and the name they were shared under. `id` is the scheme's host, so
/// each web view has an origin of its own and can't ask for another page's file.
struct PageHostPage: Equatable {
    let id: String
    let fileName: String
    let bytes: Data

    init(fileName: String, bytes: Data, id: String = "p" + UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()) {
        self.id = id
        self.fileName = fileName
        self.bytes = bytes
    }

    var url: URL {
        let name = fileName.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? "page.html"
        return URL(string: "\(PageHostPrelude.scheme)://\(id)/\(name)") ?? URL(string: "\(PageHostPrelude.scheme)://\(id)/")!
    }
}

/// What `kith-page://<host>/<path>` asks for. Only two things exist: the host's own files, by name, and this web
/// view's page. Anything else, including a sibling file of the page (the app has no way to fetch one), is not found.
enum PageHostRoute: Equatable {
    case hostFile(String)
    case page
    case notFound
    /// Another page's origin.
    case refused

    static func resolve(_ url: URL, page: PageHostPage) -> PageHostRoute {
        guard url.scheme?.lowercased() == PageHostPrelude.scheme, let host = url.host?.lowercased() else { return .notFound }
        let path = url.path(percentEncoded: false)
        if host == PageHostPrelude.hostName {
            let name = path.hasPrefix("/") ? String(path.dropFirst()) : path
            return PageHostFilesList.names.contains(name) ? .hostFile(name) : .notFound
        }
        guard host == page.id.lowercased() else { return .refused }
        return path == "/" + page.fileName || path == "/" ? .page : .notFound
    }
}

/// The names the scheme may serve from the bundle, with their MIME types. Apart from `PageHostFiles` (main-actor,
/// reads the bundle) so the route rules stay pure.
enum PageHostFilesList {
    static let mime: [String: String] = [
        "page-host.css": "text/css; charset=utf-8",
        "page-host.js": "text/javascript; charset=utf-8",
        "mermaid.min.js": "text/javascript; charset=utf-8",
        "marked.min.js": "text/javascript; charset=utf-8",
        "highlight.min.js": "text/javascript; charset=utf-8",
    ]
    static var names: Set<String> { Set(mime.keys) }
}

/// Answers a web view's requests for `kith-page://`. One per web view. Answers go out inside `start`, so no task is
/// still open when the web view stops one; `stop` has nothing to cancel.
@MainActor
final class PageHostScheme: NSObject, WKURLSchemeHandler {
    struct Answer: Equatable {
        let status: Int
        let mime: String
        let body: Data
    }

    private let page: PageHostPage
    private let css: () -> String
    private let file: (String) -> Data?
    private var composed: Data?

    init(page: PageHostPage, css: @escaping () -> String = { PageHostFiles.css }, file: @escaping (String) -> Data? = { PageHostFiles.data(named: $0) }) {
        self.page = page
        self.css = css
        self.file = file
    }

    func answer(for url: URL) -> Answer {
        switch PageHostRoute.resolve(url, page: page) {
        case let .hostFile(name):
            guard let data = file(name) else { return Self.plain(404) }
            return Answer(status: 200, mime: PageHostFilesList.mime[name] ?? "application/octet-stream", body: data)
        case .page:
            if composed == nil {
                let text = PageHostPrelude.text(from: page.bytes) ?? ""
                composed = Data(PageHostPrelude.compose(fileName: page.fileName, text: text, css: css()).utf8)
            }
            return Answer(status: 200, mime: "text/html; charset=utf-8", body: composed ?? Data())
        case .notFound: return Self.plain(404)
        case .refused: return Self.plain(403)
        }
    }

    private static func plain(_ status: Int) -> Answer {
        Answer(status: status, mime: "text/plain; charset=utf-8", body: Data((status == 403 ? "Forbidden" : "Not found").utf8))
    }

    func webView(_ webView: WKWebView, start urlSchemeTask: any WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url else {
            urlSchemeTask.didFailWithError(URLError(.badURL))
            return
        }
        let answer = answer(for: url)
        let headers = ["Content-Type": answer.mime, "Content-Length": String(answer.body.count), "Cache-Control": "no-store"]
        guard let response = HTTPURLResponse(url: url, statusCode: answer.status, httpVersion: "HTTP/1.1", headerFields: headers) else {
            urlSchemeTask.didFailWithError(URLError(.badServerResponse))
            return
        }
        urlSchemeTask.didReceive(response)
        urlSchemeTask.didReceive(answer.body)
        urlSchemeTask.didFinish()
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: any WKURLSchemeTask) {}
}
