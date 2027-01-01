import KithKit
import SwiftUI

/// How the receiver's Open button reaches the app, which knows the computers and the sign-in: it joins when needed,
/// opens the chat, and tells the owner. `note` is the line under the card while that runs ("Asking Kai's Mac…"), or the
/// host's words when it failed.
public struct ShareOpening {
    public var open: (_ card: ShareCard, _ agent: String) -> Void
    public var note: (_ card: String) -> String?

    public init(open: @escaping (ShareCard, String) -> Void, note: @escaping (String) -> String?) {
        self.open = open
        self.note = note
    }
}

/// A small label for a level: "Can ask", "Can work".
struct ShareLevelTag: View {
    let level: HostContract.ShareLevel
    var faded = false

    var body: some View {
        Text(ShareWords.level(level)).kithText(.secondary).fontWeight(.medium).foregroundStyle(faded ? Palette.muted : Palette.ink2)
            .padding(.horizontal, 7).frame(minHeight: 20)
            .background(Palette.panel, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

/// The share card of a person chat, for both sides (design 4). The owner's reads "You shared Designer · Can ask" with
/// "<name> opened it · <time>" under it; the other person's has the agent's face, name and line, and Open.
public struct ShareCardView: View {
    let card: ShareCard
    /// The owner's name, for the receiver's card.
    let ownerName: String
    /// The other person's name, for the owner's card.
    let otherName: String
    /// Milliseconds: when the card came.
    let at: Int64
    let note: String?
    let open: (String) -> Void

    public init(card: ShareCard, ownerName: String, otherName: String, at: Int64, note: String? = nil, open: @escaping (String) -> Void) {
        self.card = card
        self.ownerName = ownerName
        self.otherName = otherName
        self.at = at
        self.note = note
        self.open = open
    }

    private var agents: [HostContract.ShareEventAgent] { card.agents }
    private var names: String { ShareWords.names(agents.map(\.name)) }

    public var body: some View {
        if card.ownerSide { ownerCard } else { receiverCard }
    }

    // MARK: owner

    private var levels: String? {
        let set = Set(agents.map(\.level))
        return set.count == 1 ? set.first.map(ShareWords.level) : nil
    }

    private var ownerCard: some View {
        VStack(alignment: .trailing, spacing: 4) {
            HStack(spacing: 10) {
                faces(size: 36)
                VStack(alignment: .leading, spacing: 3) {
                    Text(card.allStopped ? "You stopped sharing \(names)" : "You shared \(names)").kithText(.body).fontWeight(.semibold)
                        .foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                    if !card.allStopped {
                        if levels != nil, let level = agents.first?.level {
                            ShareLevelTag(level: level)
                        } else {
                            ForEach(agents, id: \.agent) { agent in
                                HStack(spacing: 6) {
                                    Text(agent.name).kithText(.secondary).foregroundStyle(Palette.muted)
                                    ShareLevelTag(level: agent.level, faded: card.isStopped(agent.agent))
                                }
                            }
                        }
                    }
                }
            }
            .padding(12)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
            .frame(maxWidth: 290, alignment: .trailing)
            Text(receipt).kithText(.secondary).foregroundStyle(Palette.muted).padding(.trailing, 4)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .accessibilityElement(children: .combine)
    }

    private var receipt: String {
        if let openedAt = card.openedAt { return "\(PersonName.sentence(otherName)) opened it · \(PersonChatTime.rowLabel(for: openedAt))" }
        return "Sent"
    }

    // MARK: receiver

    private var receiverCard: some View {
        HStack(alignment: .bottom, spacing: 6) {
            PersonFace(name: ownerName, id: PersonSky.ownerSeed, size: 28)
            VStack(alignment: .leading, spacing: 10) {
                Text("\(PersonName.sentence(ownerName)) shared \(names) with you").kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
                ForEach(agents, id: \.agent) { agent in agentRow(agent) }
                if card.showsAccountRemovedLine {
                    Text(OwnAccountWords.removedLine(owner: ownerName, service: OwnService.googleDrive.name))
                        .kithText(.secondary).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
                }
                if let note {
                    Text(note).kithText(.secondary).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(12)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
            .frame(maxWidth: 290, alignment: .leading)
            Spacer(minLength: 24)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func agentRow(_ agent: HostContract.ShareEventAgent) -> some View {
        let stopped = card.isStopped(agent.agent)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 10) {
                PersonChatAgentFace(agent: agent.agent, name: agent.name, size: 40).opacity(stopped ? 0.4 : 1)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(agent.name).kithText(.body).fontWeight(.semibold).foregroundStyle(stopped ? Palette.muted : Palette.ink)
                        if !stopped { ShareLevelTag(level: agent.level) }
                    }
                    if stopped {
                        Text("\(PersonName.sentence(ownerName)) stopped sharing \(agent.name)").kithText(.secondary).foregroundStyle(Palette.muted)
                    } else {
                        if let line = agent.line, !line.isEmpty {
                            Text(line).kithText(.secondary).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
                        }
                        Text(ShareWords.levelMeaning(agent.level, owner: ownerName))
                            .kithText(.secondary).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            if !stopped {
            Button { open(agent.agent) } label: {
                Text(agents.count == 1 ? "Open \(agent.name)" : "Open").kithText(.body).fontWeight(.semibold)
                    .foregroundStyle(stopped ? Palette.muted : Palette.background)
                    .frame(maxWidth: .infinity, minHeight: 40)
                    .background(stopped ? Palette.panel : Palette.ink, in: Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("Open \(agent.name)"))
            }
        }
    }

    private func faces(size: CGFloat) -> some View {
        HStack(spacing: -10) {
            ForEach(agents.prefix(3), id: \.agent) { agent in
                PersonChatAgentFace(agent: agent.agent, name: agent.name, size: size)
            }
        }
    }
}

/// A share the owner's Mac hasn't taken yet: drawn where its card will be, until the Mac answers.
public struct ShareOutboxCardView: View {
    let row: ShareOutboxRow
    let sending: Bool
    /// The other person's name and the way to add them back, for a share the Mac refused because this account removed them.
    var name = ""
    var addBack: (() -> Void)?

    public init(row: ShareOutboxRow, sending: Bool, name: String = "", addBack: (() -> Void)? = nil) {
        self.row = row
        self.sending = sending
        self.name = name
        self.addBack = addBack
    }

    public var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            HStack(spacing: 10) {
                HStack(spacing: -10) {
                    ForEach(row.agents.prefix(3), id: \.agent) { PersonChatAgentFace(agent: $0.agent, name: $0.name, size: 36) }
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("You shared \(ShareWords.names(row.agents.map(\.name)))").kithText(.body).fontWeight(.semibold)
                        .foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                    if Set(row.agents.map(\.level)).count == 1, let level = row.agents.first?.level { ShareLevelTag(level: level) }
                }
            }
            .padding(12)
            .opacity(0.7)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Palette.border, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
            .frame(maxWidth: 290, alignment: .trailing)
            if row.removedByYou {
                Text("Not sent · \(PersonChatWords.youRemoved(name))").kithText(.secondary).foregroundStyle(Palette.muted).padding(.trailing, 4)
                if let addBack {
                    Button(action: addBack) {
                        Text(PersonChatWords.addBack(name)).kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.ink)
                            .padding(.horizontal, 12).frame(minHeight: 32)
                            .background(Palette.panel, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            } else {
                Text(row.waitingLine(sending: sending)).lineLimit(1).kithText(.secondary).foregroundStyle(Palette.muted).padding(.trailing, 4)
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .accessibilityElement(children: .combine)
    }
}
