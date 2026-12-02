import Foundation

/// What a topic's room reads of one owned computer: a page of the topic's entries across agents and threads, newest
/// page first (`before` is the oldest seq already held). Owner only.
public protocol TopicHost: Sendable {
    func topicEntries(topicId: String, before: Int64?, limit: Int) async throws -> [Entry]
}

extension HostClient: TopicHost {
    public func topicEntries(topicId: String, before: Int64?, limit: Int) async throws -> [Entry] {
        struct Res: Decodable { var entries: [Entry] }
        let res: Res = try await call(.topicEntries, HostContract.TopicEntriesParams(topicId: topicId, before: before, limit: Int64(limit)))
        return res.entries
    }
}
