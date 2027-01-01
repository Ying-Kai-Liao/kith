import Foundation

public struct EntryData: Codable, Hashable, Sendable {
    public var connectionRequest: ConnectionRequest?
    /// A memory line an older host put in the chat. Memory lives in the bot's memory settings, so it isn't shown.
    public var memory: MemoryLine?
    public var memoryFile: MemoryLine?
    /// notice: the agent summarized its context.
    public var compaction: Compaction?
    /// notice: the bot's chat starts over with this handoff.
    public var handoff: HandoffCard?
    /// The first message of a topic: what folds into one card (see `Topics`). Nil on every other entry and from older hosts.
    public var topic: EntryTopic?
    public var routineId: String?
    public var runId: String?
    /// agent, in a group room: the group routine whose run posted it (host contract `Entry`: data.routine {id, name, run}).
    /// Nil on every other message and from an older host; a stamp without an id or a name reads as nil (`EntryRoutine`).
    public var routine: EntryRoutine?
    public var text: String?
    public var final: Bool?
    /// agent: the backup chain entry that answered (`codex`, `claude:work`); nil when the agent's own account did.
    public var answeredBy: String?
    /// agent: how full the session is, in percent; the host sets it on a turn's last entry only when it should show.
    public var contextPercent: Int?
    /// user: queued | sent | cancelled | failed · tool: pending | in_progress | completed | failed · permission: pending | answered | cancelled | expired
    public var status: String?
    public var clientNonce: String?
    /// user, failed: the host lost this message before the agent surely had it, and takes `retrySend` for it. Nil on a
    /// failed message of this phone's own, and from an older host.
    public var send: EntryHeldSend?
    public var pasted: [String]?
    public var localDelivery: ChatDelivery?
    /// A local, unsent message only: it starts a new session, and the turns it gives a group. A resend needs both.
    public var localNewTask: Bool?
    public var localBudget: Int?
    /// user, queued: what the message waits for. `terminal`: a terminal holds the thread and the message goes out
    /// when it lets go (host `cards/resume.rs`). Nil otherwise, and from an older host.
    public var waitsFor: String?
    public var title: String?
    public var toolKind: String?
    /// permission: the tool that asked (`AskUserQuestion` for an agent's question to the person). Nil from a host that
    /// doesn't say, so the Feed keeps the allow / not now card for it (`FeedAskCards.isQuestion`).
    public var toolName: String?
    public var output: String?
    public var diffs: [FileDiff]?
    public var locations: [Location]?
    public var options: [PermissionOption]?
    public var selected: String?
    /// permission, answered: the host's words for what became of the answer when it isn't the option's own (an "always"
    /// kith-auth couldn't keep stayed a once grant). Shown in place of the option's outcome.
    public var outcome: String?
    public var command: String?
    public var detail: String?
    public var cwd: String?
    /// permission, in an invited person's chat: who answers it, `owner` (a guest's) or `member`. Nil on the owner's own cards.
    public var approver: String?
    /// permission: whether this account may answer it, from who the card names. Sent per viewer; nil from older hosts.
    public var canAnswer: Bool?
    /// permission, an escape card the owner hasn't answered: what the asking person's app says meanwhile
    /// ("Waiting on Kai · Music folder"). Nil from an older host and on every other card.
    public var waitingLine: String?
    /// permission, an escape card: the short subject the owner's approval bar shows ("Music folder for Ben"). Nil from an older host.
    public var barTitle: String?
    /// permission, in an invited person's chat: whose run asked, and which agent.
    /// permission: the id of the person whose run it is. notice (`personJoined`, `personLeft`): who joined or left (an object on the wire).
    public var person: EntryPerson?
    public var personName: String?
    public var agent: String?
    /// permission, from a run `kith ask` started: "<agent>, asked by <caller agent>" (or "a terminal").
    public var chain: String?
    /// permission, the owner's card for a guest's run reaching a host or helper: what its options grant (host
    /// `cards/edge.rs`). Its options are labelled by name. Nil on every other card.
    public var edge: PermissionEdge?
    public var entries: [PlanItem]?
    /// notice: info | error | divider
    public var style: String?
    /// Structured conversation data added to the existing team-tool notice.
    public var botMessage: BotMessage?
    public var heading: String?
    public var delegationId: String?
    public var sourceBotId: String?
    public var targetBotId: String?
    /// The bot that wrote it (a group shows who spoke).
    public var author: String?
    /// user, in a bot-guest chat: the outside bot that wrote it. Nil for the owner's own messages.
    public var sender: EntrySender?
    /// On a main-chat message that has a thread: its replies.
    public var thread: ThreadSummary?
    /// user, in the main chat: the first message of a task; the task goes on in its thread (see `Tasks`).
    public var task: Bool?
    /// The user's emoji reactions, oldest first.
    public var reactions: [String]?
    /// agent, a fired follow-up's reply: which follow-up it answers and the promise it quotes. Nil on every other entry.
    public var followUp: EntryFollowUpMark?
    /// Files sent with a user message.
    public var attachments: [Attachment]?
    /// Immutable files explicitly sent by the bot.
    public var files: [SharedFile]?
    /// notice: a finished voice call's length.
    public var callSeconds: Int?
    /// notice: a voice call that began and may still be going; `callSeconds` replaces it at the end.
    public var callLive: Bool?
    /// notice (divider): who started or stopped writing. Open string; see `WriterChange`.
    public var writerChange: String?
    /// permission: the agent's own description of the call, one plain line (host `cards/intent.rs`). A label, never what
    /// is granted. Nil when it gave none, and from an older host.
    public var intent: String?
    /// permission: what the host read from the call, at most four lines. Nil from an older host: the plain card shows.
    public var facts: [CardFact]?
    /// permission, auto mode: the classifier's tag as a sentence ("Safety check stopped it: ...").
    public var check: String?
    /// permission: the host could not read the call in full, so Details starts open.
    public var detailsOpen: Bool?
    /// permission, answered: an old run still holds the session this approval resumes in (host `cards/resume.rs`). Nil
    /// otherwise, and on entries from an older host.
    public var held: HeldRun?
    /// notice: when the writer changed, in ms.
    public var at: Int64?
    /// permission: `account` (pick an account for a service) or `key` (type the key). Nil on every other card. Never a value.
    public var card: String?
    /// A card drawn over the entry, its `text` being the twin (see `RichCard`). Not the permission `card` above.
    public var richCard: RichCard?
    /// permission with `card`: what the agent needs a key for (host `cards/secret.rs`).
    public var secret: SecretRequest?
    /// permission with `card` `account`: the owner's accounts for that service, each with the agents holding it.
    public var accounts: [SecretAccount]?
    /// permission with `card` `connect`: the app an agent asks to be connected (host `cards/connect.rs`).
    public var connect: ConnectRequest?
    /// permission: an agent at its monthly limit (an owner's run waits under it) or a person at their budget
    /// (host `limits.rs`). Nil on every other card.
    public var limit: LimitCardData?
    /// agent reply or bot post, in a group room: the room conversation it belongs to (host `chat/group.rs`). Nil from an
    /// older host and on entries from before. A bot-guest chat's notice carries its own bot conversation id here.
    public var conversation: String?
    /// agent reply or bot post: it came after the run it answers was over, so it started nothing. `lateWhy` says why.
    public var late: Bool?
    public var lateWhy: String?
    /// bot post: a post nobody asked for while no conversation was open. Not late: the room was simply quiet.
    public var unprompted: Bool?
    /// notice: `botJoined`, `botLeft`, `botPassed` or `botTimedOut` (a bot in a group room); its words are in `text`.
    public var notice: String?
    /// The owner's copy of a room message: the people who can't see it (ids). Shown only below their join line.
    public var hiddenFrom: [String]?
    /// agent: a room turn that did not answer (its text says why); the writer may send the message again.
    public var unanswered: Bool?
    /// permission, a room turn's card in the owner's 1:1 with the agent: the room it came from.
    public var room: String?
    /// user: who prompted it (host `prompter.rs`). Owner-only; nil on older entries and for members and bots: unknown.
    public var prompter: EntryPrompter?
    /// notice `roomCardWaiting` (the pointer to a room turn's open card), as a person is shown it: who it waits on (`owner`
    /// or a person's id; absent on an older host, which means the owner), the owner's name, `waiting` or `closed`, and for
    /// the one it waits on, what it asks (`ask`, with `card` the entry to answer).
    public var waitingOn: String?
    public var ownerName: String?
    public var state: String?
    public var ask: RoomAsk?
    /// notice `roomCardWaiting`: why it waits (`hold`: her @ of an agent not shared with her; `ask`: an agent's question) and, on a
    /// closed one, how it ended in `outcome` (`allowed`, `declined`, `expired`, `closed`; the live event only). Absent from an older host.
    public var reason: String?
    /// notice `roomCardWaiting` for a proposal to let someone in: `kind` is `roomInvite`, `proposer` is who asked and `invitee`
    /// the name asked for (serve/host/src/chat/room_invite.rs). Nil on every other pointer, and from an older host.
    public var kind: String?
    public var proposer: String?
    public var invitee: String?
    /// permission, the owner's card for a person's proposal to let someone into a room (`toolKind` `roomInvite`). Never the link.
    public var roomInvite: RoomInviteCard?

    public init(text: String? = nil, status: String? = nil, clientNonce: String? = nil) {
        self.text = text
        self.status = status
        self.clientNonce = clientNonce
    }
}

/// Who prompted a user-side entry. `kind` is `app`, `terminal`, `manager`, `schedule`, `agent` or `person` (open: a
/// later host may add more). `name` is the person or bot id, or a session label; a manager has none yet.
public struct EntryPrompter: Codable, Hashable, Sendable {
    public var kind: String
    public var name: String?

    public init(kind: String, name: String? = nil) {
        self.kind = kind
        self.name = name
    }
}

/// Why the host holds a message (host `sendrec.rs`). `text` is the host's words, shown as they come; `state` is open and
/// never switched on; the messages of one `group` go out again together.
public struct EntryHeldSend: Codable, Hashable, Sendable {
    public var state: String?
    public var text: String
    public var group: String

    public init(state: String? = nil, text: String, group: String) {
        self.state = state
        self.text = text
        self.group = group
    }
}

extension KeyedDecodingContainer {
    /// A `data.send` without its text and group is no held message, and must not cost the entry or the page it came in.
    /// `EntryData`'s synthesized decoding picks this over the generic one.
    func decodeIfPresent(_: EntryHeldSend.Type, forKey key: Key) throws -> EntryHeldSend? {
        try? decode(EntryHeldSend.self, forKey: key)
    }
}

/// A person on an entry: a plain id on a card, `{id, name}` on a room's join and leave lines.
public struct EntryPerson: Codable, Hashable, Sendable, ExpressibleByStringLiteral {
    public var id: String?
    public var name: String?
    /// The sky of their drawn face on a join or leave line, so someone who has left is still drawn.
    public var sky: Int?

    public init(id: String? = nil, name: String? = nil, sky: Int? = nil) {
        self.id = id
        self.name = name
        self.sky = sky
    }

    public init(stringLiteral value: String) { self.id = value }

    private enum CodingKeys: String, CodingKey { case id, name, sky }

    public init(from decoder: Decoder) throws {
        if let plain = try? decoder.singleValueContainer().decode(String.self) {
            id = plain
            return
        }
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name)
        sky = (try? c.decodeIfPresent(Int.self, forKey: .sky)) ?? nil
    }

    public func encode(to encoder: Encoder) throws {
        if name == nil, sky == nil, let id {
            var single = encoder.singleValueContainer()
            try single.encode(id)
            return
        }
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(id, forKey: .id)
        try c.encodeIfPresent(name, forKey: .name)
        try c.encodeIfPresent(sky, forKey: .sky)
    }
}

/// The group routine an agent's room message came from: its id and name when it ran, and the run's id. Read leniently,
/// so an odd stamp leaves the message whole and draws no routine line.
public struct EntryRoutine: Codable, Hashable, Sendable {
    public var id: String?
    public var name: String?
    public var run: String?

    public init(id: String?, name: String?, run: String? = nil) {
        self.id = id
        self.name = name
        self.run = run
    }

    private enum CodingKeys: String, CodingKey { case id, name, run }

    public init(from decoder: Decoder) throws {
        let c = try? decoder.container(keyedBy: CodingKeys.self)
        id = (try? c?.decodeIfPresent(String.self, forKey: .id)) ?? nil
        name = (try? c?.decodeIfPresent(String.self, forKey: .name)) ?? nil
        run = (try? c?.decodeIfPresent(String.self, forKey: .run)) ?? nil
    }

    /// The name the chat draws under the message; nil when the stamp has no id or no name.
    public var shownName: String? {
        guard let id, !id.isEmpty, let trimmed = name?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else { return nil }
        return trimmed
    }
}

public struct EntrySender: Codable, Hashable, Sendable {
    public var botId: String?
    /// The person who posted into a group room (host `room_post.rs`); nil on a bot's post and from an older host.
    public var person: String?
    public var name: String?
    /// The person speaking through the bot, when it says.
    public var speaker: String?
    /// `grok`, `other` or one this version doesn't know; picks the bot's face. Nil from an older host.
    public var provider: String?
    /// The sky of their drawn face (see `PersonSky`), so someone who has left is still drawn. Nil from an older host.
    public var sky: Int?
}

/// What an edge card's options grant: a host (`domains`) or a helper (`helpers`), and the job it is part of when the
/// card offers to turn that on.
public struct PermissionEdge: Codable, Hashable, Sendable {
    public var kind: String?
    public var value: String?
    public var job: String?
}

/// A memory line from an older host, known only to keep it out of the chat.
public struct MemoryLine: Codable, Hashable, Sendable {}

/// A file sent with a message; the agent reads it on the computer.
public struct Attachment: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var size: Int64

    public init(id: String, name: String, size: Int64) {
        self.id = id
        self.name = name
        self.size = size
    }

    public var isImage: Bool {
        ["png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "bmp"].contains((name as NSString).pathExtension.lowercased())
    }
}

