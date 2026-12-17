import Foundation

/// What a post's open-ended `attachment` and `items` hold, read for the cards. An attachment of a type this app
/// doesn't know is `.unknown`: its post shows as a plain card.
public enum FeedAttachment: Equatable, Sendable {
    case file(SharedFile)
    case page(file: SharedFile?, shot: SharedFile?, version: String?)
    case video(SharedFile)
    case number(value: Double, unit: String?, delta: Double?)
    case link(URL)
    /// A stack of blocks the agent pushed, held to the Feed place by the host. `twin` is the same thing as plain text:
    /// what shows when the blocks are empty or can't be read.
    case blocks([Blocks.Block], twin: String)
    case unknown

    public init?(_ value: HostContract.JSONValue?) {
        guard let value, case let .object(o) = value else { return nil }
        func file(_ key: String) -> SharedFile? {
            guard let v = o[key], case .object = v, let data = try? JSONEncoder().encode(v) else { return nil }
            return try? JSONDecoder().decode(SharedFile.self, from: data)
        }
        func number(_ key: String) -> Double? {
            switch o[key] {
            case let .int(i): Double(i)
            case let .double(d): d
            default: nil
            }
        }
        func string(_ key: String) -> String? {
            if case let .string(s)? = o[key] { s } else { nil }
        }
        switch string("type") {
        case "file":
            // Older rows carried a routine's html as a plain file: it reads as a page, with no picture.
            self = file("file").map { f in
                let name = f.name.lowercased()
                return name.hasSuffix(".html") || name.hasSuffix(".htm") ? .page(file: f, shot: nil, version: f.sha256) : .file(f)
            } ?? .unknown
        case "video": self = file("file").map(Self.video) ?? .unknown
        case "page": self = .page(file: file("file"), shot: file("shot"), version: string("version"))
        case "number": self = number("value").map { .number(value: $0, unit: string("unit"), delta: number("delta")) } ?? .unknown
        case "link":
            // https only, like the host's own rule.
            self = string("url").flatMap(URL.init(string:)).flatMap { $0.scheme == "https" ? $0 : nil }.map(Self.link) ?? .unknown
        case "blocks":
            let twin = string("twin") ?? ""
            // One unreadable block spoils the array: the twin stands in for all of it. A block of a type this app
            // doesn't know decodes fine and draws its own fallback.
            var blocks: [Blocks.Block] = []
            if let list = o["blocks"], case .array = list, let data = try? JSONEncoder().encode(list),
               let decoded = try? JSONDecoder().decode([Blocks.Block].self, from: data) { blocks = decoded }
            self = blocks.isEmpty && twin.isEmpty ? .unknown : .blocks(blocks, twin: twin)
        default: self = .unknown
        }
    }
}

/// One merged PR in a `merges` post.
public struct FeedMerge: Equatable, Sendable, Identifiable {
    public let id: String
    public let title: String
}

public extension HostContract.Post {
    var feedAttachment: FeedAttachment? { FeedAttachment(attachment) }

    /// A merges post's PRs; an item without a title shows its id.
    var merges: [FeedMerge] {
        items.compactMap { item in
            guard case let .object(o) = item, case let .string(id)? = o["id"] else { return nil }
            if case let .string(title)? = o["title"], !title.isEmpty { return FeedMerge(id: id, title: title) }
            return FeedMerge(id: id, title: id)
        }
    }
}

public extension HostContract.Story {
    /// A ring lasts three hours from the agent's last word, whether or not the host has refetched.
    static let life: Int64 = 3 * 3600 * 1000

    func isLive(nowMs: Int64) -> Bool { lastAt + Self.life > nowMs }
}
