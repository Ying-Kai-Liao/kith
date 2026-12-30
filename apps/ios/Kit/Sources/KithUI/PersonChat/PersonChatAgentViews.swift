import KithKit
import SwiftUI

/// An agent's face in a person chat. The invited person has no bot to read it from, so it comes from the agent's id and name.
public struct PersonChatAgentFace: View {
    let agent: String
    var name = ""
    var size: CGFloat = 28
    /// A group has no crew portrait: it gets the plain avatar.
    var isGroup = false
    /// The agent's own avatar source (`Bot.avatarSource`); nil falls back to a face made from its id and name.
    var source: String?
    /// The agent's own `avatarColor` (a group room shows it as Feed and Work do); empty is the default.
    var color = ""

    public init(agent: String, name: String = "", size: CGFloat = 28, isGroup: Bool = false, source: String? = nil, color: String = "") {
        self.color = color
        self.agent = agent
        self.name = name
        self.size = size
        self.isGroup = isGroup
        self.source = source
    }

    public var body: some View {
        BotAvatar(portrait: CrewAvatar.asset(source: source, id: agent, name: name, isGroup: isGroup), color: color, id: agent, size: size, showsBadge: false)
    }
}

/// The owner's sheet for one agent of a chat: what it may do here, whether the other person may use it on her own, and
/// taking it out.
public struct PersonChatAgentSheet: View {
    let agentName: String
    let contactName: String
    /// Nil once the computer no longer lists the agent in this chat (removed, or deleted).
    let level: PersonChatLevel?
    /// What the contact already has of this agent as her own, if anything.
    let shared: ShareLevel?
    let setLevel: (PersonChatLevel) -> Void
    let share: () -> Void
    let remove: () -> Void
    let agent: String
    @State private var confirmShare = false
    @State private var confirmRemove = false
    @Environment(\.dismissModal) private var dismiss

    public init(agent: String, agentName: String, contactName: String, level: PersonChatLevel?, shared: ShareLevel?,
                setLevel: @escaping (PersonChatLevel) -> Void, share: @escaping () -> Void, remove: @escaping () -> Void) {
        self.agent = agent
        self.agentName = agentName
        self.contactName = contactName
        self.level = level
        self.shared = shared
        self.setLevel = setLevel
        self.share = share
        self.remove = remove
    }

    /// Her own access: a member for work, a guest for ask.
    private var sharedLevel: ShareLevel { level == .work ? .work : .chat }

    public var body: some View {
        CardForm {
            if let level {
                CardSection("What it can do here") {
                    levelRow(.ask, "Can ask", "Answers questions. Asks you before changing anything", current: level)
                    levelRow(.work, "Can work", "Does the work asked for, on your Mac", current: level)
                }
                CardSection {
                    Button { confirmShare = true } label: {
                        SheetRow(icon: "person.badge.plus", title: "Share \(agentName) with \(PersonName.mention(contactName))",
                                 detail: shared == nil ? "It joins \(PersonName.mention(contactName))'s Crew" : "In \(PersonName.mention(contactName))'s Crew already")
                    }
                    .buttonStyle(.plain)
                    .disabled(shared != nil)
                }
                CardSection {
                    Button { confirmRemove = true } label: {
                        Text("Remove from this chat").foregroundStyle(Palette.danger)
                    }
                    .buttonStyle(.plain)
                }
            } else {
                CardSection(footer: "\(agentName) isn't in this chat any more. @ it again to bring it back.") {
                    SheetRow(icon: "person.slash", title: "No longer available")
                }
            }
            Button { dismiss() } label: {
                Text("Done").font(.body.weight(.semibold)).foregroundStyle(Palette.accent)
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.plain)
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) {
            ModalHeader {
                VStack(alignment: .leading, spacing: 0) {
                    Text("\(agentName) in this chat")
                    Text("You and \(PersonName.mention(contactName))").font(.footnote).foregroundStyle(Palette.muted)
                }
            }
        }
        .kithDialog("Share \(agentName) with \(PersonName.mention(contactName))?", isPresented: $confirmShare,
                    message: "\(agentName) joins \(PersonName.mention(contactName))'s Crew at \(ShareWords.level(sharedLevel == .work ? .work : .ask)), "
                        + "so \(PersonName.mention(contactName)) can use it outside this chat.") {
            [DialogAction("Share") { share() }]
        }
        .kithDialog("Remove \(agentName) from this chat?", isPresented: $confirmRemove,
                    message: "It stops answering here. @ it again to bring it back.") {
            [DialogAction("Remove", destructive: true) { remove(); dismiss() }]
        }
    }

    private func levelRow(_ row: PersonChatLevel, _ title: String, _ detail: String, current: PersonChatLevel) -> some View {
        Button { setLevel(row) } label: {
            SheetRow(title: title, detail: detail) {
                if current == row { Image(systemName: "checkmark").foregroundStyle(Palette.accent) }
            }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(current == row ? .isSelected : [])
    }
}

/// The invited person's sheet for one of the owner's agents she meets in a chat. The lines are inputs, so the group
/// chat's sheet reuses it with its own words.
public struct KaiAgentSheet: View {
    public struct Line: Identifiable, Equatable {
        public var id: String { title }
        public var title: String
        public var detail: String
        public init(_ title: String, _ detail: String) { (self.title, self.detail) = (title, detail) }
    }

    let agent: String
    let agentName: String
    let ownerName: String
    let lines: [Line]
    let askTitle: String
    let ask: () -> Void
    let footer: String
    @Environment(\.dismissModal) private var dismiss

    public init(agent: String, agentName: String, ownerName: String, lines: [Line], askTitle: String, footer: String, ask: @escaping () -> Void) {
        self.agent = agent
        self.agentName = agentName
        self.ownerName = ownerName
        self.lines = lines
        self.askTitle = askTitle
        self.footer = footer
        self.ask = ask
    }

    /// The sheet for an agent met in a person chat with its owner.
    public static func personChat(agent: String, agentName: String, ownerName: String, ask: @escaping () -> Void) -> KaiAgentSheet {
        let owner = PersonName.mention(ownerName), first = PersonName.sentence(ownerName)
        return KaiAgentSheet(agent: agent, agentName: agentName, ownerName: ownerName, lines: [
            Line("Where you see it", "Your chat with \(owner): \(owner) brought it in"),
            Line("What it sees", "Only this chat. Nothing of yours outside it"),
            Line("What you can do", "Read what it says here. \(first) brings it in"),
        ], askTitle: "Ask \(owner) to share \(agentName) with you",
        footer: "It isn't in your Crew and has no page for you, because it isn't yours.", ask: ask)
    }

    /// The sheet for one of the owner's agents in a group she is in (designer K['jvag:coder']): hers to read, not to start.
    public static func group(agent: String, agentName: String, ownerName: String, room: String, ask: @escaping () -> Void) -> KaiAgentSheet {
        KaiAgentSheet(agent: agent, agentName: agentName, ownerName: ownerName, lines: [
            Line("Where you see it", "\(room): \(ownerName) brought it in, and it is a member of \(room)"),
            Line("What it sees", "Only this group. Nothing of yours outside it"),
            Line("What you can do", "Read what it says here. Your @\(agentName) asks \(ownerName) first"),
        ], askTitle: "Ask \(ownerName) to share \(agentName) with you",
        footer: "It isn't in your Crew and has no page for you, because it isn't yours.", ask: ask)
    }

    public var body: some View {
        CardForm {
            HStack(spacing: 12) {
                PersonChatAgentFace(agent: agent, name: agentName, size: 48)
                VStack(alignment: .leading, spacing: 2) {
                    Text(agentName).font(.title3.weight(.semibold))
                    Text("\(PersonName.sentence(ownerName))'s agent").kithText(.secondary).foregroundStyle(Palette.muted)
                }
                Spacer()
            }
            CardSection {
                ForEach(lines) { SheetRow(title: $0.title, detail: $0.detail) }
            }
            CardSection(footer: footer) {
                Button { ask(); dismiss() } label: {
                    SheetRow(icon: "paperplane", title: askTitle, accent: true)
                }
                .buttonStyle(.plain)
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("\(agentName)") }
    }
}
