import KithKit
import SwiftUI

// In a group with people cards and the working line start where the bubbles start (designer group-people, part 13).

extension ThreadFeed {
    /// A card the chat draws for an entry, and the agent whose card it is (nil: the room's own).
    struct GroupCard: Equatable {
        var agent: String?
    }

    /// Nil for anything that is not a card. `agentIds` (name to bot id) names the agent of an invited person's question,
    /// whose pointer carries only a name.
    static func groupCard(_ e: Entry, invitee: Bool = false, agentIds: [String: String] = [:]) -> GroupCard? {
        switch e.kind {
        case "permission":
            return GroupCard(agent: RoomInviteLogic.isCard(e) ? nil : e.data.author)
        case "notice":
            if e.data.connectionRequest != nil || e.data.handoff != nil { return GroupCard(agent: e.data.author) }
            if let card = e.data.richCard, card.type == "plan" || card.type == "schedule", card.drawsInChat { return GroupCard(agent: e.data.author) }
            if invitee, !RoomInviteLogic.isInvitePointer(e), MemberGroupLogic.ask(from: e) != nil {
                return GroupCard(agent: e.data.agent.map { agentIds[$0] ?? $0 })
            }
            return nil
        default:
            return nil
        }
    }

    /// Whether the working line shows the agent's face and name: not right after that agent's own message or card.
    static func workingStartsRun(agent: String, after last: Entry?, invitee: Bool, at now: Date) -> Bool {
        guard let last else { return true }
        let author = "agent:\(agent)"
        let before = groupCard(last, invitee: invitee)?.agent.map { "agent:\($0)" } ?? groupKey(last, invitee: invitee)
        return before != author || ChatRuns.lapsed(author: author, previous: last.date, at: now, people: true)
    }
}

/// "Working…" and the time in the agent's column: no step, nothing to open.
struct GroupWorkingRow: View {
    let room: String
    let bot: Bot
    let agentId: String?
    let groupStart: Bool

    var body: some View {
        GroupAgentRow(room: room, date: nil, agentId: agentId, groupStart: groupStart && agentId != nil) {
            WorkingIndicator(bot: bot, stepless: true)
        }
        .padding(.top, groupStart ? 16 : 4)
    }
}
