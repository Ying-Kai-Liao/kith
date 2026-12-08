import Foundation

/// The files the page host serves from `kith-page://host/<name>`: a fixed list, nothing else in the app bundle (or
/// anywhere) can be reached through the scheme. The shared copies live in Resources/PageHost and Resources/Mermaid.
@MainActor
enum PageHostFiles {
    private static var cache: [String: Data] = [:]

    /// The bytes of an allow-listed file; nil for any other name, or a bundle without it.
    static func data(named name: String) -> Data? {
        guard PageHostFilesList.mime[name] != nil else { return nil }
        if let hit = cache[name] { return hit }
        guard let url = url(named: name), let data = try? Data(contentsOf: url) else { return nil }
        cache[name] = data
        return data
    }

    static var css: String { data(named: "page-host.css").flatMap { String(data: $0, encoding: .utf8) } ?? "" }

    /// A demo fixture (Screens only): the shared fixtures, copied beside the host files.
    static func fixture(named name: String) -> Data? {
        let stem = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
        for folder in [nil, "Fixtures", "PageHost/Fixtures"] {
            if let url = Bundle.module.url(forResource: stem, withExtension: ext, subdirectory: folder) {
                return try? Data(contentsOf: url)
            }
        }
        return nil
    }

    private static func url(named name: String) -> URL? {
        let stem = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
        // .process flattens or keeps the folder depending on the toolchain: look in both places.
        for folder in [nil, "PageHost", "Mermaid"] {
            if let url = Bundle.module.url(forResource: stem, withExtension: ext, subdirectory: folder) { return url }
        }
        return nil
    }
}
