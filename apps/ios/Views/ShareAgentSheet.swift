import KithKit
import KithUI
import SwiftUI

/// Share one agent: a row of faces (Someone new first, then the people added), one level line, and who has it already.
/// Picking a person and tapping Share sends the card in their chat; Someone new makes one link that adds the owner and
/// shares the agent.
struct ShareAgentSheet: View {
    let store: BotStore
    @Environment(AccountStore.self) private var accounts: AccountStore?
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
    /// The one-share page: a person who holds the agent already.
    @State private var page: SharingPerson?
    /// Kai's switch for a picked person: live for someone who holds the agent, kept until Share for someone who doesn't.
    @State private var accountsOn = false
    @State private var guest: GuestAccountsModel
    /// The routines switch kept until Share, as `accountsOn` is.
    @State private var routinesOn = false
    /// Made with the view, not in `.task`: the page can open before that ends.
    @State private var routines: GuestRoutinesModel
    private let demoStop: GuestRoutinesModel.StopQuestion?
    private let demoPage: Bool
    private let demoConfirm: Bool
    private let demoGuest: Bool

    /// The rest are for the DEBUG demo screens; the app passes none.
    init(store: BotStore, agent: String, name: String, people: PeopleStore? = nil, created: CreatedInvite? = nil,
         guest: GuestAccountsModel? = nil, routines: GuestRoutinesModel? = nil, picked: String? = nil, page: Bool = false,
         confirming: Bool = false, stopQuestion: GuestRoutinesModel.StopQuestion? = nil, failed: Bool = false) {
        self.store = store
        demoPage = page
        demoConfirm = confirming
        demoGuest = guest != nil
        _guest = State(initialValue: guest ?? GuestAccountsModel(host: NoGuestAccountsHost()))
        _picked = State(initialValue: picked)
        demoStop = stopQuestion
        _routines = State(initialValue: routines ?? GuestRoutinesModel(host: LiveGuestRoutinesHost(client: { [weak store] in store?.client })))
        self.agent = agent
        self.name = name
        let people = people ?? PeopleStore(store: store)
        _service = State(initialValue: HostSharingService(people: people, agents: { agentsOffered(on: store, plus: [agent]) }))
        _created = State(initialValue: created)
        if failed { _failure = State(initialValue: "Shared \(name) with Ben, but Ben's accounts didn't turn on. Turn the switch on to try again.") }
    }

    /// Everyone the owner has a live contact with, whoever added whom, and the people the owner removed (shown as Removed).
    private var contacts: [Contact] {
        (chats?.contacts ?? []).filter { $0.live || $0.endedBy == .me }.sorted { PersonChatNames.display($0) < PersonChatNames.display($1) }
    }

    private func removed(_ contact: Contact) -> Bool { !contact.live }

    /// The contacts who hold the agent, from the same holders the "Has <agent>" rows list: by account when the Mac knows it,
    /// else by name.
    private var holderContacts: Set<String> {
        Set(holders.compactMap { holder in
            let host = service.store.people.first { $0.personId == holder.person.id }
            return contacts.first { contact in
                if let user = host?.userId, !user.isEmpty { return contact.other.userId == user }
                let name = PersonChatNames.display(contact)
                return name != PersonChatNames.placeholder && name.lowercased() == holder.person.name.lowercased()
            }?.contactId
        })
    }

    private func has(_ contact: Contact) -> Bool { holderContacts.contains(contact.contactId) }

    /// Someone-new links made for this agent that nobody has used yet.
    private var pendingLinks: [HostInvite] { service.store.pending.filter { $0.agents[agent] != nil } }

    private var holders: [(person: SharingPerson, share: Share)] { service.holders(of: agent) }

    var body: some View {
        Group {
            if let person = page {
                sharePage(person)
            } else if let created {
                SomeoneNewView(invite: created, agent: agent, name: name, avatar: store.bots.values.first { $0.hqAgent == agent }?.avatarSource, back: { self.created = nil })
            } else {
                form
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { if page == nil { ModalHeader("Share \(name)") } }
        .task {
            await service.reload()
            if !demoGuest, let client = store.client { guest = GuestAccountsModel(host: client) }
            async let accounts: Void = guest.load()
            await routines.load(agent: agent)
            await accounts
            if demoPage, page == nil { page = holders.first { $0.person.id == "ben" }?.person }
        }
    }

    // MARK: guest accounts

    /// The host's person for a contact: by account when the Mac knows it, else by name.
    private func hostPerson(_ contact: Contact) -> HostPerson? {
        let people = service.store.people
        if let hit = people.first(where: { !($0.userId ?? "").isEmpty && $0.userId == contact.other.userId }) { return hit }
        let name = PersonChatNames.display(contact)
        return name == PersonChatNames.placeholder ? nil : people.first { $0.name.lowercased() == name.lowercased() }
    }

    private func holds(_ contact: Contact) -> HostPerson? { has(contact) ? hostPerson(contact) : nil }

    /// "Routines for Ben" under the level line, for a picked person. For someone the computer has a share for, the live
    /// value; for someone who doesn't hold the agent, the choice kept until Share. Nothing while neither is known.
    @ViewBuilder private func routinesSwitch(_ contact: Contact) -> some View {
        if !routines.unsupported, routines.answered, contact.live {
            let who = PersonChatNames.display(contact)
            let host = hostPerson(contact)
            let row = host.flatMap { routines.row(agent: agent, person: $0.personId) }
            if let host, let row {
                GuestRoutinesToggle(personName: who, isOn: row.on, enabled: !routines.busy,
                                    stopped: routines.stoppedLine(agent: agent, person: host.personId, name: who),
                                    error: routines.error(agent: agent, person: host.personId)) { on in
                    failure = nil
                    Task { await routines.set(on, agent: agent, person: host.personId, name: who, computer: store.hostName) }
                }
                .padding(.top, 14)
            } else if !has(contact), service.store.loaded {
                GuestRoutinesToggle(personName: who, isOn: routinesOn) { on in
                    if on { failure = nil }
                    routinesOn = on
                }
                .padding(.top, 14)
            }
        }
    }

    /// "Can use Ben's accounts" under the level line, for a picked person (not for Someone new: a link can't carry it).
    @ViewBuilder private func accountsSwitch(_ contact: Contact) -> some View {
        if !guest.unsupported, contact.live {
            let host = holds(contact)
            VStack(alignment: .leading, spacing: 6) {
                GuestAccountsToggle(personName: PersonChatNames.display(contact), agentName: name, computer: store.hostName,
                                    isOn: host.map { guest.isOn(agent: agent, person: $0.personId) } ?? accountsOn,
                                    inUse: host.map { guest.services(agent: agent, person: $0.personId) } ?? [],
                                    enabled: !guest.busy) { on in
                    if on { failure = nil }
                    if let host { Task { await guest.set(on, agent: agent, person: host.personId) } } else { accountsOn = on }
                }
                if let error = guest.error { PageErrorLine(error) }
            }
            .padding(.top, 14)
        }
    }

    /// After a share with a person who didn't hold the agent: the switches they asked for go to the computer.
    private func applySwitches(_ contact: Contact) async -> Bool {
        let wantsRoutines = routinesOn && !routines.unsupported
        let wantsAccounts = accountsOn
        guard wantsRoutines || wantsAccounts else { return true }
        await service.reload()
        let host = hostPerson(contact)?.personId
        let who = PersonChatNames.display(contact)
        // Named first: the compiler can't type these closures inside the call.
        let turnOnRoutines: @MainActor () async -> Bool = {
            guard let host else { return false }
            return await routines.set(true, agent: agent, person: host, name: who, computer: store.hostName)
        }
        let turnOnAccounts: @MainActor () async -> Bool = {
            guard let host else { return false }
            return await guest.set(true, agent: agent, person: host)
        }
        let failed = await GuestRoutineWords.afterShare(agent: name, person: who,
                                                        routines: wantsRoutines ? turnOnRoutines : nil,
                                                        accounts: wantsAccounts ? turnOnAccounts : nil)
        guard let failed else { return true }
        // The one line says it. From here on they hold the agent, so the switches show and set what the computer says.
        routines.clearError()
        guest.error = nil
        routinesOn = false
        accountsOn = false
        await routines.load(agent: agent)
        failure = failed
        return false
    }

    /// What seeds the face of someone in the computer's list.
    private func seed(_ personId: String) -> String { store.roomPeopleList.first { $0.personId == personId }?.seed ?? personId }

    private func sharePage(_ person: SharingPerson) -> some View {
        let share = holders.first { $0.person.id == person.id }?.share
        let contact = contacts.first { hostPerson($0)?.personId == person.id }
        let added = contact.flatMap { chats?.addedAt($0.contactId) }.map { OwnAccountWords.added(atMs: $0) }
        return GuestSharePage(personName: person.name, personId: seed(person.id), hostPerson: person.id, agent: agent, agentName: name,
                              level: share?.level ?? .chat, added: added, computer: store.hostName,
                              model: guest, routines: routines,
                              backLabel: "Share \(name)", confirming: demoConfirm, stopQuestion: demoStop,
                              setLevel: { level in Task { _ = await service.setLevel(level, of: agent, for: person.id) } },
                              stop: { Task { _ = await service.unshare(.agent(agent), from: person.id); page = nil } },
                              back: { page = nil })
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
                if let contact = contacts.first(where: { $0.contactId == picked }) {
                    routinesSwitch(contact)
                    accountsSwitch(contact)
                }
                if let failure {
                    Text(failure).kithText(.secondary).foregroundStyle(Palette.danger).padding(.top, 10)
                }
                if !holders.isEmpty { hasIt }
                if !pendingLinks.isEmpty { pendingList }
            }
            .padding(.horizontal, KithSpacing.gutter)
            .padding(.bottom, 100)
        }
        .overlay(alignment: .bottom) {
            if let contact = contacts.first(where: { $0.contactId == picked }) {
                VStack(spacing: 8) {
                    if removed(contact) {
                        Text(PersonChatWords.youRemoved(PersonChatNames.display(contact))).kithText(.body).foregroundStyle(Palette.secondary)
                    }
                    Button { share(with: contact) } label: {
                        Text(removed(contact) ? PersonChatWords.addBack(PersonChatNames.display(contact)) : "Share with \(PersonName.mention(PersonChatNames.display(contact)))")
                            .frame(maxWidth: .infinity, minHeight: 28)
                    }
                    .buttonStyle(.primary)
                }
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
                Text("Someone new").kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1).fixedSize()
            }
            .frame(minWidth: 80)
        }
        .buttonStyle(.plain)
        .disabled(making || store.client == nil)
    }

    private func face(_ contact: Contact) -> some View {
        let id = contact.contactId
        let who = PersonChatNames.display(contact)
        let on = picked == id
        let had = has(contact)
        return Button {
            picked = on ? nil : id
            accountsOn = false
            routinesOn = false
            routines.clearError()
            guest.error = nil
        } label: {
            VStack(spacing: 4) {
                PersonFace(name: who, id: accounts?.drawnSeed(userId: contact.other.userId, else: id) ?? contact.other.userId, size: 52)
                    .overlay(Circle().strokeBorder(Palette.ink, lineWidth: on ? 2.5 : 0).padding(-3))
                    .overlay(alignment: .bottomTrailing) {
                        if on {
                            Image(systemName: "checkmark.circle.fill").font(.system(size: 18)).foregroundStyle(Palette.ink, Palette.background)
                        }
                    }
                Text(who).kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1)
                if removed(contact) {
                    Text("Removed").font(.system(size: 10.5)).foregroundStyle(Palette.muted)
                } else if had {
                    Text("Has it").font(.system(size: 10.5)).foregroundStyle(Palette.muted)
                }
            }
            .frame(width: 80)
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
                    Button { if !holder.share.everyone { page = holder.person } } label: {
                        HStack(spacing: 10) {
                            PersonFace(name: holder.person.name, id: seed(holder.person.id), size: 30)
                            Text(PersonName.title(holder.person.name)).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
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

    /// A quiet list under the main action: each open link with its expiry and a way to cancel it.
    private var pendingList: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Links not used yet").kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.muted).padding(.top, 22)
            VStack(spacing: 0) {
                ForEach(Array(pendingLinks.enumerated()), id: \.element.inviteId) { index, invite in
                    if index > 0 { Divider() }
                    HStack(spacing: 10) {
                        Image(systemName: "link").font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.secondary).frame(width: 30)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Link for \(name)").kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                            Text("Works once, expires in \(RelativeTime.until(invite.expiry))").kithText(.secondary).foregroundStyle(Palette.secondary)
                        }
                        Spacer()
                        Button("Cancel") { Task { await service.store.revokeInvite(invite.inviteId) } }
                            .buttonStyle(.plain).foregroundStyle(Palette.danger).disabled(service.busy)
                    }
                    .frame(minHeight: 50)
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
        let notHolder = !has(contact)
        Task {
            // A removed person is added back first; the same share then goes with its own request id.
            _ = contact.live ? await chats.share(rows, with: id, host: host) : await chats.addBack(rows, with: id, host: host)
            guard !chats.outbox(id).contains(where: \.removedByYou) else { return }
            if notHolder {
                let applied = await applySwitches(contact)
                if !applied { return }
            }
            dismiss()
        }
    }

    /// Someone new: one link that adds the owner and shares the agent at Can ask. No name, note, address or rooms.
    private func makeLink() async {
        guard let client = store.client, !making else { return }
        making = true
        failure = nil
        defer { making = false }
        do {
            created = try await client.createInvite(name: nil, personId: nil, agents: [agent: .guest])
            await service.reload()
        } catch {
            failure = (error as? LocalizedError)?.errorDescription ?? "Couldn't make the link. Try again."
        }
    }
}

/// The link for someone who isn't on Kith yet: a QR of the same string, share and copy.
struct SomeoneNewView: View {
    let invite: CreatedInvite
    let agent: String
    let name: String
    var avatar: String?
    let back: () -> Void
    @State private var copied = false

    var body: some View {
        VStack(spacing: 14) {
            ZStack {
                Text("Someone new").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                HStack {
                    Button(action: back) {
                        Image(systemName: "chevron.left").font(.system(size: 16, weight: .semibold)).foregroundStyle(Palette.ink)
                            .frame(width: 44, height: 44)
                    }
                    .accessibilityLabel(Text("Back"))
                    Spacer()
                }
            }
            HStack(spacing: -10) {
                SkyPatch(id: "kai", size: 54, isYou: true)
                PersonChatAgentFace(agent: agent, name: name, size: 66, source: avatar)
            }
            Text("Send \(name) to someone new").kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
            Text("The link adds you and shares \(name). Works once, for 7 days.").kithText(.secondary).foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            QRCodeImage(invite.link).frame(width: 190, height: 190).padding(10)
                .background(Color.white, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            Text("Or scan it here with the phone's Camera").kithText(.secondary).foregroundStyle(Palette.muted)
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
