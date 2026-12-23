import KithKit
import Foundation

/// What a topic's room asks of this computer's store.
extension BotStore {
    /// A room's reader: one topic's entries, from the computer.
    public func roomStore(topic id: String) -> RoomStore {
        RoomStore(topicId: id, pageSize: roomPageSize, host: { [weak self] in self?.roomHostOverride ?? self?.client })
    }

    /// Entries the store holds that belong to the topic, in any chat, rows aside included: what arrived live while the
    /// room was open.
    public func entries(inTopic id: String) -> [Entry] {
        entries.values.flatMap { $0.filter { $0.topicId == id } }
    }

    /// One message from a room's box. No optimistic row: the host files it aside, so it never shows in the chat it is
    /// stored in, and the room draws it from the answer.
    @discardableResult
    public func sendFromRoom(_ plan: RoomSend.Plan, nonce: String = UUID().uuidString) async throws -> Entry {
        let client = try await ready()
        let entry = try await client.send(botId: plan.botId, text: plan.text, clientNonce: nonce, from: plan.from)
        upsert(entry)
        return entry
    }

    /// The topics an agent is working on now, for the live line under a Work row.
    public var liveTopics: [String: [String]] {
        WorkLive.topics(bots: Array(bots.values), root: { chat, thread in
            self.entries[chat]?.first { $0.id == thread }
        })
    }
}
