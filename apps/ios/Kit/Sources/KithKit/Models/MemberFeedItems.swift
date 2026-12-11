import Foundation

/// One post of an invited person's Feed, with the computer it came from and whose it is. Plain values; the screens
/// pass the names in.
public struct MemberFeedPost: Identifiable, Equatable, Sendable {
    public var computer: ComputerID
    /// The owner's display name ("Kai"), for the label of an agent that isn't shared with the person.
    public var owner: String
    public var post: HostContract.MemberPost
    /// The agent is one the owner shared with this person.
    public var shared: Bool

    public init(computer: ComputerID, owner: String, post: HostContract.MemberPost, shared: Bool) {
        self.computer = computer
        self.owner = owner
        self.post = post
        self.shared = shared
    }

    public var id: String { "\(computer)/\(post.id)" }
}

/// A row of the Feed list: an owned computer's post or an invited-to computer's.
public enum FeedItem: Identifiable, Equatable, Sendable {
    case owner(HostContract.Post)
    case member(MemberFeedPost)

    public var id: String {
        switch self {
        case .owner(let post): post.id
        case .member(let post): post.id
        }
    }

    public var updatedAt: Int64 {
        switch self {
        case .owner(let post): post.updatedAt
        case .member(let post): post.post.updatedAt
        }
    }
}

public enum MemberFeed {
    /// What closes the Feed of a person who owns no computer.
    public static let endLine = "That\u{2019}s everything from chats you\u{2019}re in"

    /// Owned posts and member posts by time, newest first; equal times keep the order given (owned first).
    public static func merge(owned: [HostContract.Post], member: [MemberFeedPost]) -> [FeedItem] {
        let items = owned.map(FeedItem.owner) + member.map(FeedItem.member)
        return items.enumerated().sorted { a, b in
            a.element.updatedAt != b.element.updatedAt ? a.element.updatedAt > b.element.updatedAt : a.offset < b.offset
        }.map(\.element)
    }

    /// "coder \u{00B7} Kai's" for an agent the owner didn't share with the person; the agent's name alone otherwise.
    public static func label(agent: String, owner: String, shared: Bool) -> String {
        shared ? agent : "\(agent) \u{00B7} \(InviteeCrew.possessive(owner))"
    }

    /// The posts of one computer's `memberFeed` page, marked with whether their agent is shared.
    public static func posts(_ posts: [HostContract.MemberPost], computer: ComputerID, owner: String,
                             granted: [GrantedAgent]?) -> [MemberFeedPost] {
        posts.map { MemberFeedPost(computer: computer, owner: owner, post: $0, shared: AccessLevel.agentRole($0.agent, granted: granted) != nil) }
    }
}

/// What a shared agent's page says about the person's use and access (host `myUsage`, hello `grantedAgents`).
public enum SharedAgentGlance {
    /// "$20", "$3.50": cents as dollars, no cents for a whole dollar.
    static func money(_ cents: Int64) -> String {
        cents % 100 == 0 ? "$\(cents / 100)" : String(format: "$%.2f", Double(cents) / 100)
    }

    /// The "This month" row: what she has used, and who pays. nil when the host has no answer for the agent (an older
    /// host, or a ledger that says nothing), so the row stays out.
    public static func usage(_ row: HostContract.MyUsageAgent?, owner: String) -> (title: String, detail: String)? {
        guard let row else { return nil }
        let amount: String
        switch (row.spentCents, row.limitCents, row.limitUnknown == true) {
        case (let spent?, _, true): amount = "\(money(spent)) \u{00B7} Limit unknown"
        case (nil, _, true): amount = "Limit unknown"
        case (let spent?, let limit?, false): amount = "\(money(spent)) of \(money(limit))"
        case (let spent?, nil, false): amount = money(spent)
        case (nil, let limit?, false): amount = "\(money(limit)) limit"
        case (nil, nil, false): return nil
        }
        return ("This month", "\(amount) \u{00B7} \(owner) pays")
    }

    /// What she can do with the agent; nil for an agent that isn't granted.
    public static func access(_ role: InviteRole?, owner: String) -> (title: String, detail: String)? {
        switch role {
        case .member: ("You can", "Chat and start tasks")
        case .guest: ("You can", "Chat and ask")
        case nil: nil
        }
    }
}
    }
}
