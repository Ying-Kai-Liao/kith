import KithKit
import KithUI
import SwiftUI

/// Share one agent: a row of faces (Someone new first, then the people added), one level line, and who has it already.
/// Picking a person and tapping Share sends the card in their chat; Someone new makes one link that adds the owner and
/// shares the agent.
struct ShareAgentSheet: View {
    let store: BotStore
    let agent: String
    let name: String
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(\.dismissModal) private var dismiss
    @State private var service: HostSharingService
    @State private var created: CreatedInvite?
    @State private var picked: String?
    @State private var level: HostContract.ShareLevel = .ask
    @State private var making = false
    @State private var failure: String?
    @State private var changing: SharingPerson?

    /// `people` and `created` are for the DEBUG demo screens; the app passes neither.
    init(store: BotStore, agent: String, name: String, people: PeopleStore? = nil, created: CreatedInvite? = nil) {
        self.store = store
        self.agent = agent
        self.name = name
        let people = people ?? PeopleStore(store: store)
        _service = State(initialValue: HostSharingService(people: people, agents: { agentsOffered(on: store, plus: [agent]) }))
        _created = State(initialValue: created)
    }

    /// The people the owner added, who can be shared with by a card.
    private var contacts: [Contact] {
        (chats?.contacts ?? []).filter { $0.live && $0.role == .inviter }.sorted { PersonChatNames.display($0) < PersonChatNames.display($1) }
    }

    private func has(_ contact: Contact) -> Bool {
        service.store.people.first { $0.userId == contact.other.userId }?.agents[agent] != nil
    }

    private var holders: [(person: SharingPerson, share: Share)] { service.holders(of: agent) }

    var body: some View {
        Group {
            if let created {
                SomeoneNewView(invite: created, agent: agent, name: name, back: { self.created = nil })
            } else {
                form
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Share \(name)") }
        .task { await service.reload() }
        .kithDialog("\(changing?.name ?? "")", isPresented: Binding(get: { changing != nil }, set: { if !$0 { changing = nil } }),
                    message: "What \(changing?.name ?? "") can do with \(name).") {
            guard let person = changing else { return [] }
            return [
                DialogAction("Can ask") { Task { _ = await service.setLevel(.chat, of: agent, for: person.id) } },
                DialogAction("Can work") { Task { _ = await service.setLevel(.work, of: agent, for: person.id) } },
                DialogAction("Stop sharing \(name)", destructive: true) { Task { _ = await service.unshare(.agent(agent), from: person.id) } },
            ]
        }
    }

    private var form: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(alignment: .top, spacing: 14) {
                        someoneNew
                        ForEach(contacts, id: \.contactId) { face($0) }
                    }
                    .padding(.horizontal, 2).padding(.vertical, 6)
                }
                ShareLevelLine(level: $level).padding(.top, 14)
                if let failure {
                    Text(failure).kithText(.secondary).foregroundStyle(Palette.danger).padding(.top, 10)
                }
                if !holders.isEmpty { hasIt }
            }
            .padding(.horizontal, KithSpacing.gutter)
            .padding(.bottom, 100)
        }
        .overlay(alignment: .bottom) {
            if let contact = contacts.first(where: { $0.contactId == picked }) {
                Button { share(with: contact) } label: {
                    Text("Share with \(PersonChatNames.display(contact))").frame(maxWidth: .infinity, minHeight: 28)
                }
                .buttonStyle(.primary)
                .padding(.horizontal, KithSpacing.gutter).padding(.bottom, 12).padding(.top, 8)
                .background(Palette.background.opacity(0.94))
            }
        }
    }

    private var someoneNew: some View {
        Button { Task { await makeLink() } } label: {
            VStack(spacing: 6) {
                Image(systemName: "plus").font(.system(size: 20, weight: .semibold)).foregroundStyle(Palette.ink)
                    .frame(width: 52, height: 52).background(Palette.panel, in: Circle())
                Text("Someone new").kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1)
            }
            .frame(width: 70)
        }
        .buttonStyle(.plain)
        .disabled(making || store.client == nil)
    }

    private func face(_ contact: Contact) -> some View {
        let id = contact.contactId
        let who = PersonChatNames.display(contact)
        let on = picked == id
        let had = has(contact)
        return Button { picked = on ? nil : id } label: {
            VStack(spacing: 4) {
                PersonFace(name: who, id: id, size: 52)
                    .overlay(Circle().strokeBorder(Palette.ink, lineWidth: on ? 2.5 : 0).padding(-3))
                    .overlay(alignment: .bottomTrailing) {
                        if on {
                            Image(systemName: "checkmark.circle.fill").font(.system(size: 18)).foregroundStyle(Palette.ink, Palette.background)
                        }
                    }
                Text(who).kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1)
                if had { Text("Has it").font(.system(size: 10.5)).foregroundStyle(Palette.muted) }
            }
            .frame(width: 70)
            .opacity(had && !on ? 0.5 : 1)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var hasIt: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Has \(name)").kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.muted).padding(.top, 22)
            VStack(spacing: 0) {
                ForEach(Array(holders.enumerated()), id: \.element.person.id) { index, holder in
                    if index > 0 { Divider() }
                    Button { if !holder.share.everyone { changing = holder.person } } label: {
                        HStack(spacing: 10) {
                            SkyPatch(id: holder.person.id, size: 30)
                            Text(holder.person.name).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                            Spacer()
                            Text(holder.share.level?.title ?? "").kithText(.secondary).foregroundStyle(Palette.secondary)
                            if !holder.share.everyone { Image(systemName: "chevron.right").font(.system(size: 12)).foregroundStyle(Palette.muted) }
                        }
                        .frame(minHeight: 50).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 12)
            .background(Palette.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
    }

    private func share(with contact: Contact) {
        guard let chats else { return }
        let rows = [ShareOutboxRow.Agent(agent: agent, name: name, level: level)]
        let id = contact.contactId
        let host = store.client
        Task { _ = await chats.share(rows, with: id, host: host) }
        dismiss()
    }

    /// Someone new: one link that adds the owner and shares the agent at Can ask. No name, note, address or rooms.
    private func makeLink() async {
        guard let client = store.client, !making else { return }
        making = true
        failure = nil
        defer { making = false }
        do {
            created = try await client.createInvite(name: nil, personId: nil, agents: [agent: .guest])
        } catch {
            failure = (error as? LocalizedError)?.errorDescription ?? "Couldn't make the link. Try again."
        }
    }
}

/// The link for someone who isn't on Kith yet: a QR of the same string, the link, share and copy.
struct SomeoneNewView: View {
    let invite: CreatedInvite
    let agent: String
    let name: String
    let back: () -> Void
    @State private var copied = false

    var body: some View {
        VStack(spacing: 14) {
            HStack {
                Button(action: back) {
                    Image(systemName: "chevron.left").font(.system(size: 16, weight: .semibold)).foregroundStyle(Palette.ink)
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(Text("Back"))
                Spacer()
            }
            PersonChatAgentFace(agent: agent, name: name, size: 64)
            Text("Send \(name) to someone new").kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
            Text("They get \(name) and a chat with you. Works once, for 7 days.").kithText(.secondary).foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            QRCodeImage(invite.link).frame(width: 190, height: 190).padding(10)
                .background(Color.white, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            Text(invite.link).font(.system(.caption, design: .monospaced)).foregroundStyle(Palette.secondary)
                .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
            Spacer(minLength: 0)
            HStack(spacing: 10) {
                ShareLink(item: invite.link) {
                    Label("Share link", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity, minHeight: 28)
                }
                .buttonStyle(.primary)
                Button {
                    UIPasteboard.general.string = invite.link
                    copied = true
                } label: {
                    Image(systemName: copied ? "checkmark" : "doc.on.doc").frame(width: 28, height: 28)
                }
                .buttonStyle(.secondary)
                .accessibilityLabel(Text("Copy link"))
            }
        }
        .padding(.horizontal, KithSpacing.gutter).padding(.bottom, 16)
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}
