import KithKit
import SwiftUI

/// What the Add sheet opens on: a person to give agents to (a needs-you row) or add back.
struct PersonPreset: Identifiable, Hashable {
    var personId: String?
    /// Give the missing agents only; the person is in the room already.
    var giveOnly = false
    /// Open "Invite someone" with the person picked (their invite ran out).
    var invite = false
    var id: String { "\(personId ?? "new")-\(giveOnly)-\(invite)" }
}

/// Room info > People (SPEC §1): needs-you rows first, then the owner, people in the room, invited, and a collapsed
/// "Earlier". Hidden while the host's `rooms.people` setting is off: then only the owner's own row shows.
struct RoomPeopleSection: View {
    @Environment(BotStore.self) private var model
    let group: Bot
    let store: RoomPeopleStore
    let openAdd: (PersonPreset?) -> Void
    @State private var removing: HostPerson?
    /// A person in the group who lacks some of its agents, whose row was tapped: Give or Remove.
    @State private var choosing: HostPerson?
    @State private var cancelling: InvitedRow?
    @State private var showEarlier = false

    private var parts: (agents: [RoomAgent], outside: [String]) {
        RoomPeopleLogic.parts(members: group.members, find: { model.bots[$0] }, outsideName: { _ in "Bot" })
    }

    // Off hides the section, unless someone still has an open stay: the owner can still remove them.
    private var enabled: Bool { store.showsPeople }

    var body: some View {
        let agents = parts.agents
        let people = store.people.people
        let needs = RoomPeopleLogic.needsKai(stays: store.stays, people: people, agents: agents)
        let members = RoomPeopleLogic.inTheRoom(stays: store.stays, people: people, agents: agents)
        let invited = RoomPeopleLogic.invitedRows(invites: store.people.invites, people: people, room: group.id, agents: agents)
        let gone = RoomPeopleLogic.earlier(stays: store.stays, people: people).filter { p in !invited.contains { $0.invite.personId == p.personId } }
        VStack(alignment: .leading, spacing: 20) {
            ForEach(needs) { needsAlert($0, people: people) }
            PageSection("People") {
                PageGrid {
                    OwnerPageRow(room: group.id)
                    if enabled {
                        ForEach(members) { person in
                            memberRow(person, missing: RoomPeopleLogic.missing(person, agents: agents))
                        }
                        ForEach(invited) { item in
                            PageRow(title: item.name, subtitle: invitedLine(item), trailing: invitedAction(item)) {
                                TileIcon(systemName: "person.badge.plus")
                            }
                        }
                        if !gone.isEmpty {
                            PageRow(title: "Earlier", subtitle: "\(gone.count) \(gone.count == 1 ? "person" : "people")", trailing: .text(showEarlier ? "Hide" : "Show"),
                                    open: { withAnimation(Motion.layout) { showEarlier.toggle() } }) {
                                TileIcon(systemName: "clock")
                            }
                            if showEarlier {
                                ForEach(gone) { person in
                                    PageRow(title: person.name, subtitle: "", trailing: .pill("Add back") { openAdd(PersonPreset(personId: person.personId)) }) {
                                        PersonFace(name: person.name, id: person.seed, size: 46, sky: person.sky)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if enabled, !(members.isEmpty && needs.isEmpty && invited.isEmpty) {
                PageFooter(RoomPeopleStore.joiningNote(project: group.project))
            }
            if let error = store.error { PageErrorLine(error) }
        }
        .kithDialog(RoomPeopleLogic.removeTitle(removing?.name, group: group.name), isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                    message: RoomPeopleLogic.removeMessage(removing?.name, group: group.name)) {
            let target = removing
            return [DialogAction("Remove", destructive: true) { if let target { Task { _ = await store.remove(target.personId) } } }]
        }
        .kithDialog(choosing?.name ?? "", isPresented: Binding(get: { choosing != nil }, set: { if !$0 { choosing = nil } }),
                    message: choosing.map { RoomPeopleLogic.cantUseLine(RoomPeopleLogic.missing($0, agents: agents)) }) {
            guard let target = choosing else { return [] }
            return [DialogAction(RoomPeopleLogic.giveLabel(RoomPeopleLogic.missing(target, agents: agents))) { openAdd(PersonPreset(personId: target.personId, giveOnly: true)) },
                    DialogAction("Remove", destructive: true) { removing = target }]
        }
        .kithDialog(RoomPeopleLogic.cancelInviteTitle(cancelling?.name), isPresented: Binding(get: { cancelling != nil }, set: { if !$0 { cancelling = nil } }),
                    message: RoomPeopleLogic.cancelInviteMessage(cancelling?.name, group: group.name), cancel: "Keep") {
            let target = cancelling
            return [DialogAction("Cancel invite", destructive: true) { if let target { Task { await store.people.revokeInvite(target.invite.inviteId); await store.load() } } }]
        }
    }

    /// Someone in the group. Lacking some of its agents is said on the row, whose one button then gives them; a tap offers Remove too.
    @ViewBuilder private func memberRow(_ person: HostPerson, missing: [RoomAgent]) -> some View {
        let lacks = model.isOwner && !missing.isEmpty
        PageRow(title: person.name, subtitle: lacks ? RoomPeopleLogic.cantUseLine(missing) : RoomFaces.invitedByYou,
                trailing: !model.isOwner ? .none : lacks ? .pill(RoomPeopleLogic.giveLabel(missing)) { openAdd(PersonPreset(personId: person.personId, giveOnly: true)) }
                    : .pill("Remove") { removing = person },
                open: lacks ? { choosing = person } : nil) {
            PersonFaceButton(face: model.face(person.personId, name: person.name, in: group.id), room: group.id, size: 46)
        }
    }

    private func needsAlert(_ r: NeedsKaiRow, people: [HostPerson]) -> some View {
        let person = people.first { $0.personId == r.personId }
        let detail = r.kind == .revoked ? "\(r.name)'s access is revoked. No agent answers here until \(r.name) is removed or restored." : "\(PersonName.sentence(r.name)) has none of the agents here."
        let action: PageAlert.Action = r.kind == .missing
            ? .init(RoomPeopleLogic.giveLabel(r.missing)) { openAdd(PersonPreset(personId: r.personId, giveOnly: true)) }
            : .init("Remove") { removing = person }
        return PageAlert(title: "\(r.name) can't open \(group.name)", detail: detail, action: store.busy ? nil : action)
    }

    private func invitedLine(_ item: InvitedRow) -> String {
        switch item.state {
        case .ranOut: "\(PersonName.sentence(item.name))'s invite ran out"
        case .waiting: "Invited · joins when \(PersonName.mention(item.name)) accepts"
        case .accepted: item.missing.isEmpty ? "Accepted · joining…" : "Accepted · joins once \(PersonName.mention(item.name)) has \(RoomPeopleLogic.joined(item.missing.map(\.name)))"
        }
    }

    private func invitedAction(_ item: InvitedRow) -> PageRowTrailing {
        switch item.state {
        case .ranOut: .pill("Invite again") { openAdd(PersonPreset(personId: item.invite.personId, invite: true)) }
        case .accepted where !item.missing.isEmpty: .pill("Give \(RoomPeopleLogic.joined(item.missing.map(\.name)))") { openAdd(PersonPreset(personId: item.invite.personId, giveOnly: true)) }
        case .waiting: .pill("Cancel") { cancelling = item }
        default: .none
        }
    }
}

extension HostPerson {
    /// "Active now", or how long ago they were last seen; empty when never.
    var seenLine: String {
        if devices.contains(where: { $0.connected == true }) { return "Active now" }
        guard let last = lastSeen else { return "" }
        let hours = max(1, Int(Date.now.timeIntervalSince(last) / 3600))
        return hours >= 48 ? "Seen \(hours / 24) d ago" : "Seen \(hours) h ago"
    }
}

extension RoomPeopleStore {
    /// Shown while the host's `rooms.people` setting is on, or someone still has an open stay (the owner can still remove them).
    var showsPeople: Bool { (enabled == true || stays.contains { $0.leftGen == nil }) && !people.unsupported }

    /// Whether people can be added now: only with the setting on.
    var canAddPeople: Bool { enabled == true && !people.unsupported }

    /// The room's answer rule, said once: it changes when a person joins (an invite alone doesn't).
    static func answerRule(_ store: RoomPeopleStore?) -> String {
        let joined = store?.stays.contains { $0.leftGen == nil } == true
        return joined ? "Agents answer only when @'d." : "Agents answer in turn, or only the ones you @."
    }

    /// The people store the editor reads: the demo shot gets a fixed one, nothing talks to a host.
    @MainActor static func forEditor(room: String, store: BotStore) -> RoomPeopleStore {
        #if DEBUG
        if DemoScreens.name == "room-editor-people" { return .demoEditor(room: room, agents: store.bots[room]?.members ?? []) }
        if DemoScreens.name == "room-people-info" { return .demoGroupPeople(room: room, people: store.roomPeopleList) }
        #endif
        return RoomPeopleStore(room: room, store: store)
    }

    /// With a room project set, people also get it (with your agents) while in the room, so the note says so.
    nonisolated static func joiningNote(project: String? = nil) -> String {
        guard let project, !project.isEmpty else { return "People see only what's said after joining. Every card comes to you." }
        return "People see only what's said after joining, and can use \(project) with your agents. Every card comes to you."
    }
}

/// Room info > People > Add (SPEC §2): invited people split into "Can join" and "Needs access", the join card and the
/// grant card (give access and add in one step). A room with an outside bot takes no people; the sheet says so.
struct AddPersonSheet: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    let group: Bot
    let store: RoomPeopleStore
    let preset: PersonPreset?
    @State private var pick: String?
    @State private var roles: [String: InviteRole] = [:]
    @State private var inviting: String?
    @State private var invitingNew = false

    init(group: Bot, store: RoomPeopleStore, preset: PersonPreset?) {
        self.group = group
        self.store = store
        self.preset = preset
        _pick = State(initialValue: preset?.invite == true ? nil : preset?.personId)
        _invitingAgain = State(initialValue: preset?.invite == true ? preset?.personId : nil)
    }
    @State private var invitingAgain: String?

    private var parts: (agents: [RoomAgent], outside: [String]) {
        RoomPeopleLogic.parts(members: group.members, find: { model.bots[$0] }, outsideName: { _ in "Bot" })
    }

    private var giveOnly: Bool { preset?.giveOnly == true && pick == preset?.personId }

    var body: some View {
        let agents = parts.agents
        let block = RoomPeopleLogic.block(agents: agents, outside: parts.outside)
        let groups = RoomPeopleLogic.pickerGroups(people: store.people.people, stays: store.stays, agents: agents)
        let picked = store.people.people.first { $0.personId == pick }
        VStack(spacing: 0) {
            ModalHeader("Add to \(group.name)") {}
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    if let block {
                        Text(block.text(room: group.name)).kithText(.body).foregroundStyle(Palette.muted)
                    } else {
                        if groups.canJoin.isEmpty && groups.needsAccess.isEmpty { Text("You haven't invited anyone yet.").kithText(.body).foregroundStyle(Palette.muted) }
                        if !groups.canJoin.isEmpty { list("Can join") { ForEach(groups.canJoin) { choice($0, agents: agents) } } }
                        if !groups.needsAccess.isEmpty { list("Needs access") { ForEach(groups.needsAccess) { choice($0, agents: agents) } } }
                    }
                    if block == nil {
                        Button { invitingNew = true } label: {
                            HStack(spacing: 14) {
                                Image(systemName: "person.badge.plus").foregroundStyle(Palette.muted).frame(width: 40, height: 40)
                                Text("Invite someone new…").kithText(.topBar).foregroundStyle(Palette.ink)
                                Spacer()
                            }
                            .padding(.horizontal, 14).frame(minHeight: 56).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
                    }
                    if let picked, block == nil { card(picked, agents: agents) }
                    if let error = store.error { Text(error).kithText(.secondary).foregroundStyle(Palette.danger) }
                }
                .padding(.horizontal, 20).padding(.bottom, 24)
            }
        }
        .background(Palette.background)
        .animation(Motion.layout, value: pick)
        .task { await store.load(); await model.refreshAllRoomPeople() }
        .onChange(of: pick) { roles = [:] }
        .kithSheet(item: Binding(get: { invitingAgain.map { IdBox(id: $0) } }, set: { invitingAgain = $0?.id })) { box in
            InviteSheet(store: model, people: store.people, prefill: InvitePrefill(rooms: [group.id], personId: box.id))
        }
        .kithSheet(isPresented: $invitingNew) { InviteSheet(store: model, people: store.people, prefill: InvitePrefill(rooms: [group.id])) }
    }

    private func list(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title.uppercased()).font(.system(size: 13, weight: .semibold)).tracking(0.8).foregroundStyle(Palette.muted).padding(.leading, 4)
            VStack(spacing: 0) { content() }.overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
        }
    }

    private func choice(_ r: PickerRow, agents: [RoomAgent]) -> some View {
        let detail = !r.missing.isEmpty ? "Doesn't have \(RoomPeopleLogic.joined(r.missing.map(\.name)))"
            : !r.accepted ? "Hasn't accepted the invite yet · sees \(group.name) once \(r.person.name) does" : "Has \(RoomPeopleLogic.joined(agents.map(\.name)))"
        return Button { pick = pick == r.id ? nil : r.id } label: {
            HStack(spacing: 14) {
                PersonFace(name: r.person.name, id: r.person.seed, size: 40, sky: r.person.sky)
                VStack(alignment: .leading, spacing: 2) {
                    Text(r.person.name).kithText(.topBar).foregroundStyle(Palette.ink).lineLimit(1)
                    Text(detail).kithText(.secondary).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 8)
                if pick == r.id { Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.ink) }
            }
            .padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 56).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(pick == r.id ? .isSelected : [])
    }

    @ViewBuilder private func card(_ person: HostPerson, agents: [RoomAgent]) -> some View {
        let missing = RoomPeopleLogic.missing(person, agents: agents)
        let names = RoomPeopleLogic.joined(missing.map(\.name))
        VStack(alignment: .leading, spacing: 12) {
            if missing.isEmpty {
                Text("\(person.name) joins \(group.name).").kithText(.topBar).foregroundStyle(Palette.ink)
                fact("eye", "\(person.name) sees what's said from now on, not before.")
                fact("at", "\(RoomPeopleLogic.joined(agents.map(\.name))) answer \(person.name) only when \(person.name) @'s them. Every card comes to you.") // pronoun-ok: about bots, agents or things
            } else {
                Text(giveOnly ? "Give \(person.name) \(names)." : "Give \(person.name) \(names) to add \(person.name).").kithText(.topBar).foregroundStyle(Palette.ink)
                ForEach(missing) { agent in
                    HStack {
                        Text(agent.name).kithText(.agentName).foregroundStyle(Palette.ink)
                        Spacer()
                        Picker(agent.name, selection: Binding(get: { roles[agent.id] ?? .guest }, set: { roles[agent.id] = $0 })) {
                            ForEach(InviteRole.allCases, id: \.self) { Text($0.title).tag($0) }
                        }
                        .pickerStyle(.segmented).frame(maxWidth: 170)
                    }
                }
                Text("\(person.name) can then use \(names) in a 1:1 too.").kithText(.secondary).foregroundStyle(Palette.muted)
            }
            HStack(spacing: 10) {
                Button { Task { await finish(person, missing: missing) } } label: {
                    Group { if store.busy { Spinner(size: 14) } else { Text(missing.isEmpty ? "Add \(person.name)" : giveOnly ? "Give access" : "Give access and add").font(.system(size: 17, weight: .semibold)) } }
                        .foregroundStyle(Palette.background).frame(maxWidth: .infinity, minHeight: 48).background(Palette.ink, in: Capsule())
                }
                .buttonStyle(.plain).disabled(store.busy)
                Button { pick = nil } label: {
                    Text("Cancel").font(.system(size: 17, weight: .semibold)).foregroundStyle(Palette.ink)
                        .frame(maxWidth: .infinity, minHeight: 48).overlay(Capsule().strokeBorder(Palette.border, lineWidth: 1))
                }
                .buttonStyle(.plain).disabled(store.busy)
            }
        }
        .padding(16).frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
    }

    private func fact(_ icon: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: icon).font(.system(size: 13)).foregroundStyle(Palette.muted).frame(width: 18)
            Text(text).kithText(.body).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func finish(_ person: HostPerson, missing: [RoomAgent]) async {
        var given: [String: InviteRole] = [:]
        for agent in missing { given[agent.id] = roles[agent.id] ?? .guest }
        let names = missing.map(\.name)
        let ok = missing.isEmpty ? await store.add(person.personId) : giveOnly ? await store.give(person, given) : await store.grantAndAdd(person, given, names: names)
        if ok { dismiss() }
    }
}

private struct IdBox: Identifiable { var id: String }
