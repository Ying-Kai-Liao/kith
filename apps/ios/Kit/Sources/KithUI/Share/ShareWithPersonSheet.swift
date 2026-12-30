import KithKit
import SwiftUI

/// The one level line of a share sheet: what the person can do, Can ask unless changed. Tapping it opens the two choices.
public struct ShareLevelLine: View {
    @Binding var level: HostContract.ShareLevel

    public init(level: Binding<HostContract.ShareLevel>) { _level = level }

    public var body: some View {
        Menu {
            ForEach([HostContract.ShareLevel.ask, .work], id: \.self) { choice in
                Button { level = choice } label: {
                    if choice == level { Label(ShareWords.level(choice), systemImage: "checkmark") } else { Text(ShareWords.level(choice)) }
                }
            }
        } label: {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(ShareWords.level(level)).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    Text(ShareWords.levelMeaning(level)).kithText(.secondary).foregroundStyle(Palette.secondary)
                        .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.muted)
            }
            .padding(.horizontal, 14).padding(.vertical, 11)
            .background(Palette.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .accessibilityLabel(Text("What \(ShareWords.level(level)) means: \(ShareWords.levelMeaning(level))"))
    }
}

/// "Share with Ben": the owner's agents with tick boxes, one level line, Share. Opens from the person chat (its chip and its
/// + menu) and from the person's page. The sheet only queues the share: the card shows in the chat, and where the Mac
/// can't be reached it waits there ("Sends when your Mac is on").
public struct ShareWithPersonSheet: View {
    let store: PersonChatStore
    let contactId: String
    /// The agents the owner can share.
    let agents: [PersonChatAgentChoice]
    /// The computer that answers `shareAgent` now, when the screen has it; nil sends later, from the outbox.
    let host: (any PersonChatHost)?
    @State private var picked: Set<String>
    @State private var level: HostContract.ShareLevel = .ask
    @State private var working = false
    @Environment(\.dismissModal) private var dismiss

    public init(store: PersonChatStore, contactId: String, agents: [PersonChatAgentChoice], preselect: String? = nil,
                host: (any PersonChatHost)? = nil) {
        self.store = store
        self.contactId = contactId
        self.agents = agents
        self.host = host
        _picked = State(initialValue: Set([preselect ?? agents.first?.agent].compactMap { $0 }))
    }

    private var name: String { store.contact(contactId).map(PersonChatNames.display) ?? "" }

    /// The sign-in line shows until the first share to this person goes out, and only when the contact answer has an address.
    private var signedIn: String? {
        guard !store.hasShared(contactId) else { return nil }
        return ShareWords.signedIn(email: store.contact(contactId)?.other.email)
    }

    /// This account removed the person (the cloud says so, or the Mac refused a share for that reason): the sheet stays open
    /// and offers Add back, which sends the same share again.
    private var removed: Bool {
        let contact = store.contact(contactId)
        return (contact?.live == false && contact?.endedBy == .me) || store.outbox(contactId).contains { $0.removedByYou }
    }

    private var chosen: [PersonChatAgentChoice] { agents.filter { picked.contains($0.agent) } }

    private var buttonTitle: String {
        chosen.count == 1 ? "Share \(chosen[0].name)" : chosen.isEmpty ? "Share" : "Share \(chosen.count) agents"
    }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Share with \(PersonName.mention(name))")
                    if let signedIn { Text(signedIn).font(.footnote).foregroundStyle(Palette.muted).lineLimit(1) }
                }
            }
            ScrollView {
                VStack(spacing: 0) {
                    if agents.isEmpty {
                        Text("Your agents show here when your Mac is connected.").kithText(.secondary).foregroundStyle(Palette.muted)
                            .padding(.vertical, 24)
                    }
                    ForEach(agents) { agent in row(agent) }
                    ShareLevelLine(level: $level).padding(.top, 16)
                }
                .padding(.horizontal, KithSpacing.gutter)
                .padding(.bottom, 100)
            }
        }
        .background(Palette.background)
        .overlay(alignment: .bottom) {
            VStack(spacing: 8) {
                if removed {
                    Text(PersonChatWords.youRemoved(name)).kithText(.body).foregroundStyle(Palette.secondary)
                    Button(action: addBack) {
                        Text(PersonChatWords.addBack(name)).frame(maxWidth: .infinity, minHeight: 28)
                    }
                    .buttonStyle(.primary)
                    .disabled(working)
                } else {
                    Button(action: share) {
                        Text(buttonTitle).frame(maxWidth: .infinity, minHeight: 28)
                    }
                    .buttonStyle(.primary)
                    .disabled(chosen.isEmpty || working)
                }
            }
            .padding(.horizontal, KithSpacing.gutter).padding(.bottom, 12).padding(.top, 8)
            .background(Palette.background.opacity(0.94))
        }
    }

    private func row(_ agent: PersonChatAgentChoice) -> some View {
        let on = picked.contains(agent.agent)
        return Button {
            if on { picked.remove(agent.agent) } else { picked.insert(agent.agent) }
        } label: {
            HStack(spacing: 12) {
                PersonChatAgentFace(agent: agent.agent, name: agent.name, size: 38, source: agent.avatar)
                VStack(alignment: .leading, spacing: 2) {
                    Text(agent.name).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    if let line = agent.line, !line.isEmpty { Text(line).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1) }
                }
                Spacer(minLength: 8)
                Image(systemName: on ? "checkmark.circle.fill" : "circle").font(.system(size: 24))
                    .foregroundStyle(on ? Palette.ink : Palette.border)
            }
            .padding(.vertical, 9)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var rows: [ShareOutboxRow.Agent] { chosen.map { ShareOutboxRow.Agent(agent: $0.agent, name: $0.name, level: level) } }

    /// Queues the share and closes: the card, and any wait, show in the chat. Stays open when the Mac says the person was removed.
    private func share() {
        let rows = rows
        guard !rows.isEmpty, !working else { return }
        let id = contactId
        working = true
        Task {
            _ = await store.share(rows, with: id, host: host)
            working = false
            if !removed { dismiss() }
        }
    }

    private func addBack() {
        let rows = rows
        let id = contactId
        guard !working else { return }
        working = true
        Task {
            let done = await store.addBack(rows, with: id, host: host)
            working = false
            if done, !removed { dismiss() }
        }
    }
}
