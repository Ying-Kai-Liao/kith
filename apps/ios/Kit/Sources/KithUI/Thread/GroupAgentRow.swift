import KithKit
import SwiftUI

/// An agent's message in a group with people: its picture in the face column beside the first message of a run, then
/// name and time on one line, as a person's (designer group-people). Later messages of a run keep the column.
struct GroupAgentRow<Message: View>: View {
    let entry: Entry
    let agentId: String?
    let groupStart: Bool
    @ViewBuilder let message: Message
    @Environment(BotStore.self) private var model
    @State private var sheet: GroupAgent?

    var body: some View {
        // An invited person has no bots of the room's to read; an agent that is not hers is the owner's, and says so.
        let invited = model.myRooms[entry.botId] != nil
        let agent = invited ? model.groupAgents(entry.botId).first { $0.id == agentId } : nil
        let name = agent?.name ?? model.authorName(agentId)
        HStack(alignment: .top, spacing: 8) {
            if groupStart {
                face(invited: invited, name: name).accessibilityHidden(true)
            } else {
                Color.clear.frame(width: 36, height: 0)
            }
            VStack(alignment: .leading, spacing: 4) {
                if groupStart { header(name: name, agent: agent) }
                message
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .kithSheet(item: $sheet) { agent in
            let owner = model.groupOwner(entry.botId)
            KaiAgentSheet.group(agent: agent.id, agentName: agent.name, ownerName: owner, room: model.myRooms[entry.botId]?.name ?? "this group") {
                model.setComposerDraft("Could you share \(agent.name) with me?", for: entry.botId)
            }
        }
    }

    @ViewBuilder private func face(invited: Bool, name: String) -> some View {
        if !invited, let bot = agentId.flatMap({ model.bots[$0] }) {
            CharacterAvatar(bot: bot, size: 36, animated: false).shadow(color: Palette.ink.opacity(0.12), radius: 3, y: 2)
        } else {
            let look = model.agentLook(agentId ?? "", in: entry.botId)
            PersonChatAgentFace(agent: agentId ?? "", name: name, size: 36, source: look.source, color: look.color)
                // A look that arrives later replaces the guess at once.
                .transaction { $0.animation = nil }
        }
    }

    @ViewBuilder private func header(name: String, agent: GroupAgent?) -> some View {
        let whose = agent.flatMap { $0.isMine ? nil : "\(InviteeCrew.possessive(PersonName.first(model.groupOwner(entry.botId)))) agent" }
        let line = HStack(alignment: .firstTextBaseline, spacing: 7) {
            Text(name).kithText(.agentName).foregroundStyle(Palette.ink).lineLimit(1).layoutPriority(1)
            if let whose {
                Text(whose).font(KithFonts.inter(12, relativeTo: .caption)).foregroundStyle(Palette.muted).lineLimit(1)
            }
            Text(entry.date, style: .time).font(KithFonts.inter(12, relativeTo: .caption)).foregroundStyle(Palette.muted).fixedSize()
            if entry.data.isLate { LateTag() }
        }
        if let agent, !agent.isMine {
            Button { sheet = agent } label: { line.contentShape(Rectangle()) }
                .buttonStyle(.plain)
                .accessibilityHint("About it")
        } else {
            line.accessibilityElement(children: .combine)
        }
    }
}
