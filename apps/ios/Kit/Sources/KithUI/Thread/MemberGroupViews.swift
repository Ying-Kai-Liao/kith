import KithKit
import SwiftUI

// An invited person's group with the owner's agents (designer pp_pages.py jasmine(), S['jv:demo']): the top note, the notes a
// waiting pointer becomes, her own questions, and the agent labels over the bubbles. The ordinary group chat draws the rest.

/// A quiet centered line of the room (`.ppn`): an optional face, the words, and a bold part after the dot.
struct GroupNoteLine<Face: View>: View {
    let lead: String
    var emphasis: String?
    @ViewBuilder var face: Face

    var body: some View {
        HStack(alignment: .center, spacing: 6) {
            face
            (Text(lead) + (emphasis.map { Text(" \u{00B7} ") + Text($0).fontWeight(.medium).foregroundColor(Palette.ink) } ?? Text("")))
                .font(.system(size: 12)).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 20)
        .accessibilityElement(children: .combine)
    }
}

extension GroupNoteLine where Face == EmptyView {
    init(lead: String, emphasis: String? = nil) { self.init(lead: lead, emphasis: emphasis) { EmptyView() } }
}

/// The top of the group: who started it and whose agents are in it. Only what the room's agents and her grants say.
struct MemberGroupTopNote: View {
    let room: String
    @Environment(BotStore.self) private var model

    var body: some View {
        if let line = MemberGroupLogic.topNote(owner: model.groupOwner(room), agents: model.groupAgents(room), startedFromChat: false) {
            GroupNoteLine(lead: line).padding(.vertical, 8)
        }
    }
}

/// A room pointer, for the invited person: a note ("coder asked Kai · waiting on Kai"), or her own question with its answers.
struct MemberPointerRow: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        let room = entry.botId
        let agents = model.groupAgents(room)
        if RoomInviteLogic.isInvitePointer(entry) {
            // Her ask (or someone's in the room) to let a person in: a quiet note, no card and never a link.
            if let note = RoomInviteLogic.note(for: entry, owner: model.groupOwner(room), mine: model.roomInvitesAsked[room] ?? [], entries: model.chat(room),
                                          me: MemberGroupLogic.myName(members: model.myRooms[room]?.members)) {
                GroupNoteLine(lead: note.lead, emphasis: note.waiting)
            }
        } else if let ask = MemberGroupLogic.ask(from: entry) {
            MemberAskCard(ask: ask)
        } else if let note = MemberGroupLogic.note(for: entry, entries: model.chat(room), agents: agents, owner: model.groupOwner(room)) {
            GroupNoteLine(lead: note.lead, emphasis: note.waiting) {
                if note.kind == .ownerAsk || note.kind == .answered, let agent = MemberGroupLogic.agent(named: entry.data.agent, in: agents) {
                    PersonChatAgentFace(agent: agent.id, name: agent.name, size: 16, source: model.agentLook(agent.id, in: room).source,
                                        color: model.agentLook(agent.id, in: room).color)
                }
            }
        }
    }
}

/// An agent's question to her (`ppask you`): its face, the question, who asks, and the agent's own answers. A question that
/// closed under her (Kai answered first) shows as answered, without buttons.
struct MemberAskCard: View {
    let ask: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        let answered = model.roomAsksClosed.contains(ask.id)
        let question = FeedAskCards.question(for: ask, bot: nil, bots: [:])
        let inRoom = MemberGroupLogic.agent(named: ask.data.agent, in: model.groupAgents(ask.botId))
        let agent = inRoom?.name ?? question?.agent ?? ask.data.agent ?? "The agent"
        HStack(alignment: .top, spacing: 10) {
            PersonChatAgentFace(agent: inRoom?.id ?? agent, name: agent, size: 30, source: model.agentLook(inRoom?.id ?? agent, in: ask.botId).source,
                                color: model.agentLook(inRoom?.id ?? agent, in: ask.botId).color)
            VStack(alignment: .leading, spacing: 3) {
                Text(question?.title ?? "").font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
                Text(answered ? "\(agent) · answered" : "\(agent) asks you")
                    .font(.system(size: 12)).foregroundStyle(Palette.muted)
                if let question, !answered {
                    QuestionAnswerButtons(options: question.options, answering: model.answering[ask.id], quiet: Palette.bubbleUser) { option in
                        model.answerRoomAsk(ask, option: option)
                    }
                    .disabled(model.isOffline)
                    .padding(.top, 5)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(12)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .accessibilityElement(children: .contain)
        .padding(.top, 8)
    }
}

/// The name over a reply in her group: her own agent's name, the owner's as "coder · Kai's" (a tap opens what it is to her).
struct MemberAgentLabel: View {
    let room: String
    let agentId: String?
    @Environment(BotStore.self) private var model
    @State private var sheet: GroupAgent?

    var body: some View {
        let agent = model.groupAgents(room).first { $0.id == agentId }
        let owner = model.groupOwner(room)
        HStack(spacing: 8) {
            PersonChatAgentFace(agent: agentId ?? "", name: agent?.name ?? model.authorName(agentId), size: 24,
                                source: model.agentLook(agentId ?? "", in: room).source, color: model.agentLook(agentId ?? "", in: room).color)
                // A look that arrives later replaces the guess at once.
                .transaction { $0.animation = nil }
            if let agent, !agent.isMine {
                Button { sheet = agent } label: {
                    (Text(agent.name).foregroundColor(Palette.ink) + Text(" \u{00B7} \(InviteeCrew.possessive(owner))").foregroundColor(Palette.muted))
                        .kithText(.agentName).frame(minHeight: 44, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(agent.name), \(InviteeCrew.possessive(owner)) agent. About it")
            } else {
                Text(agent?.name ?? model.authorName(agentId)).kithText(.agentName).foregroundStyle(Palette.ink)
            }
        }
        .kithSheet(item: $sheet) { agent in
            KaiAgentSheet.group(agent: agent.id, agentName: agent.name, ownerName: owner, room: model.myRooms[room]?.name ?? "this group") {
                model.setComposerDraft("Could you share \(agent.name) with me?", for: room)
            }
        }
    }
}
