import Foundation

/// On the reply a fired follow-up made (`entry.data.followUp`): the follow-up it answers and the promise it quotes.
public struct EntryFollowUpMark: Codable, Hashable, Sendable {
    public var id: String
    public var job: String?
    public var quote: String?

    public init(id: String, job: String? = nil, quote: String? = nil) {
        self.id = id
        self.job = job
        self.quote = quote
    }
}
