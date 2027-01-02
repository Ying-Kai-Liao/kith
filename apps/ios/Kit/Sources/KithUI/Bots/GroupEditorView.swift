import KithKit
import SwiftUI

/// Create a group chat, or change its name, what it's for and who's in it. Bots are
/// picked like recipients: chips on top, a search, and the bots not in it yet.
public struct GroupEditorView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    /// The group being edited; nil creates one.
    let groupId: String?
    @State private var name: String
    @State private var about: String
    @State private var members: [String]
    @State private var labels: String
    @State private var query = ""
    /// A new group starts in the picker; an existing one shows its members first.
    @State private var adding: Bool
    @State private var saving = false
    @State private var error: String?
    @State private var confirmDelete: Bot?
    /// The owner's view of who else is in the room; nil for a new group and for non-owners.
    @State private var roomPeople: RoomPeopleStore?
    @State private var addingPerson: PersonPreset?
    /// A new group's people: who can be picked, who is, each one's role for the agents the row gives, and a link for somebody new.
    @State private var known: PeopleStore?
    @State private var pickedPeople: [String] = []
    @State private var roles: [String: InviteRole] = [:]
    @State private var newPerson = false
    @State private var showAllPeople = false
    /// The id every try of this Create carries.
    @State private var request: GroupRequest?

    public init(group: Bot? = nil, members: [String] = []) {
        groupId = group?.id
        _name = State(initialValue: group?.name ?? "")
        _about = State(initialValue: group?.description ?? "")
        _members = State(initialValue: group?.members ?? members)
        _labels = State(initialValue: (group?.labels ?? []).joined(separator: ", "))
        _adding = State(initialValue: group == nil && members.isEmpty)
    }

    private var picked: [Bot] { members.compactMap { model.bots[$0] } }
    /// Bots that can still join, filtered by the search.
    private var candidates: [Bot] {
        let q = query.trimmingCharacters(in: .whitespaces)
        return model.roster.filter { !$0.isGroup && !members.contains($0.id) && (q.isEmpty || $0.name.localizedCaseInsensitiveContains(q)) }
    }
    private var isNew: Bool { groupId == nil }
    private var canSave: Bool { !members.isEmpty && !saving }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader(isNew ? "New group chat" : "Group chat") {
                if saving {
                    Spinner()
                } else {
                    IconButton(isNew ? "Create" : "Save", systemImage: "checkmark") { save() }
                        .disabled(!canSave)
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 28) {
                    VStack(spacing: 10) {
                        GroupAvatar(members: picked, size: 84)
                            .animation(Motion.layout, value: members)
                        TextField(defaultName, text: $name)
                            .textFieldStyle(.plain)
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(Palette.text)
                            .multilineTextAlignment(.center)
                            .padding(.top, 6)
                        TextField("What this group works on", text: $about, axis: .vertical)
                            .textFieldStyle(.plain)
                            .lineLimit(1...4)
                            .font(.subheadline)
                            .foregroundStyle(Palette.secondary)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    if !isNew { labelsSection }
                    peopleSection
                    newGroupPeople
                    VStack(alignment: .leading, spacing: 0) {
                        Text("Agents and bots")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Palette.secondary)
                            .padding(.bottom, 4)
                        ForEach(picked) { bot in
                            memberRow(bot) {
                                IconButton("Remove \(bot.name)", systemImage: "xmark") { toggle(bot.id) }
                            }
                            .transition(.opacity)
                        }
                        if adding {
                            TextField("Search agents and bots", text: $query)
                                .fieldBox(fill: Palette.surface)
                                .onSubmit { if let first = candidates.first(where: { !(withPeople && isOutside($0)) }) { toggle(first.id) } }
                                .padding(.vertical, 6)
                            ForEach(candidates) { bot in
                                Button { toggle(bot.id) } label: {
                                    memberRow(bot, dimmed: true) {
                                        Image(systemName: "plus.circle").font(.system(size: 18)).foregroundStyle(Palette.secondary)
                                    }
                                }
                                .buttonStyle(PressScale())
                                .accessibilityLabel("Add \(bot.name)")
                                // With people picked, a bot they can't be in a group with is not offered.
                                .disabled(withPeople && isOutside(bot))
                                .opacity(withPeople && isOutside(bot) ? 0.4 : 1)
                            }
                        } else if !candidates.isEmpty {
                            Button { withAnimation(Motion.layout) { adding = true } } label: {
                                HStack(spacing: 14) {
                                    Image(systemName: "plus").font(.system(size: 16)).foregroundStyle(Palette.secondary).frame(width: 32)
                                    Text("Add Agent or Bot").foregroundStyle(Palette.secondary)
                                    Spacer(minLength: 0)
                                }
                                .frame(minHeight: 48)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(PressScale())
                        }
                        Text(withPeople ? "Agents answer only when @'d." : RoomPeopleStore.answerRule(roomPeople))
                            .font(.caption)
                            .foregroundStyle(Palette.tertiary)
                            .padding(.top, 10)
                    }
                    .animation(Motion.layout, value: members)
                    if isNew { labelsSection }
                    if let error {
                        Text(error).font(.footnote).foregroundStyle(Palette.danger).transition(.opacity)
                    }
                    if let group = groupId.flatMap({ model.bots[$0] }) {
                        Button("Delete group chat", role: .destructive) { confirmDelete = group }
                            .foregroundStyle(Palette.danger)
                            .buttonStyle(PressScale())
                    }
                }
                .padding(.horizontal, 20)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Palette.background)
        .deleteBotConfirmation($confirmDelete) { dismiss() }
        .kithSheet(item: $addingPerson) { preset in
            if let group = groupId.flatMap({ model.bots[$0] }), let roomPeople { AddPersonSheet(group: group, store: roomPeople, preset: preset.personId == nil && !preset.giveOnly ? nil : preset) }
        }
        .onChange(of: addingPerson) { _, now in
            // Closing the sheet without inviting reloads too: harmless, and it shows an invite made inside.
            if now == nil, let roomPeople { Task { await roomPeople.load() } }
        }
        .task {
            guard isNew, model.picksPeopleInNewGroup, known == nil else { return }
            let store = PeopleStore.forNewGroup(model)
            known = store
            await store.load()
            #if DEBUG
            if DemoScreens.name == "room-new-picked" {
                pickedPeople = ["ines", "callum"]
                newPerson = true
            }
            #endif
        }
        .task {
            // Same as Room info: only the owner reads a room's people, and only for a group that exists.
            guard let groupId, model.isOwner, roomPeople == nil else { return }
            let store = RoomPeopleStore.forEditor(room: groupId, store: model)
            roomPeople = store
            await store.load()
        }
    }

    private var labelsSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Labels")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.secondary)
                .padding(.bottom, 4)
            TextField("launch, q4 plan", text: $labels)
                .fieldBox(fill: Palette.surface)
                .textInputAutocapitalization(.never)
                .accessibilityLabel("Labels")
            Text("Up to 5, separated by commas. They filter the room list.") // pronoun-ok: about bots, agents or things
                .font(.caption)
                .foregroundStyle(Palette.tertiary)
                .padding(.top, 6)
        }
    }

    // MARK: People in a new group

    private var newParts: (agents: [RoomAgent], outside: [String]) {
        RoomPeopleLogic.parts(members: members, find: { model.bots[$0] }, outsideName: { _ in "Bot" })
    }
    private func isOutside(_ bot: Bot) -> Bool { bot.botGuest != nil || (bot.hqAgent ?? "").isEmpty }
    private var choices: [HostPerson] { NewGroupLogic.pickable(known?.people ?? []) }
    /// The people picked by name, in the order they were; nobody while an outside bot is in the group.
    private var chosen: [HostPerson] {
        newParts.outside.isEmpty ? pickedPeople.compactMap { id in choices.first { $0.personId == id } } : []
    }
    private var linkPicked: Bool { newPerson && newParts.outside.isEmpty }
    private var withPeople: Bool { isNew && (!chosen.isEmpty || linkPicked) }

    /// Who is in the group from the start. Only for the owner of a computer that knows how (`picksPeopleInNewGroup`).
    @ViewBuilder private var newGroupPeople: some View {
        if isNew, let known, known.loaded, !known.unsupported {
            let parts = newParts
            let rest = choices.filter { !pickedPeople.contains($0.personId) }
            VStack(alignment: .leading, spacing: 0) {
                Text("People")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .padding(.bottom, 4)
                personRow("You", trailing: "Owner") {
                    PersonFace(name: "", id: PersonSky.ownerSeed, size: 32, sky: model.ownerSky)
                }
                if let bot = parts.outside.first {
                    caption(NewGroupLogic.outsideBotNote(bot))
                } else {
                    ForEach(chosen) { person in
                        pickedRow(person.name, key: person.personId, missing: RoomPeopleLogic.missing(person, agents: parts.agents)) { face(person) } remove: { togglePerson(person.personId) }
                    }
                    ForEach(showAllPeople ? rest : Array(rest.prefix(max(0, 4 - chosen.count)))) { person in
                        let lacks = NewGroupLogic.lacksLine(RoomPeopleLogic.missing(person, agents: parts.agents))
                        addRow(person.name, line: lacks) { face(person) } add: { togglePerson(person.personId) }
                    }
                    if !showAllPeople, choices.count > 4 {
                        Button { withAnimation(Motion.layout) { showAllPeople = true } } label: {
                            Text("Show all \(choices.count)").foregroundStyle(Palette.secondary)
                                .padding(.leading, 46).frame(maxWidth: .infinity, minHeight: 48, alignment: .leading).contentShape(Rectangle())
                        }
                        .buttonStyle(PressScale())
                    }
                    if newPerson {
                        pickedRow("New person", key: Self.newPersonKey, missing: parts.agents) { linkTile } remove: { toggleLink() }
                    } else {
                        addRow("Invite with a link", line: nil, plus: false) { linkTile } add: { toggleLink() }
                    }
                    if let note = NewGroupLogic.peopleNote(picked: chosen, agents: parts.agents, link: newPerson) { caption(note) }
                }
            }
            .animation(Motion.layout, value: parts.agents)
        }
    }

    /// The new person's key in `roles`: no person id has a space.
    private static let newPersonKey = "new person"

    private func togglePerson(_ id: String) {
        withAnimation(Motion.layout) {
            if pickedPeople.contains(id) { pickedPeople.removeAll { $0 == id } } else { pickedPeople.append(id) }
        }
    }
    private func toggleLink() { withAnimation(Motion.layout) { newPerson.toggle() } }

    private func face(_ person: HostPerson) -> some View {
        PersonFace(name: person.name, id: person.seed, size: 32, sky: person.sky)
    }
    private var linkTile: some View { Image(systemName: "link").font(.system(size: 15)).foregroundStyle(Palette.secondary).frame(width: 32) }

    private func caption(_ text: String) -> some View {
        Text(text).font(.caption).foregroundStyle(Palette.tertiary).fixedSize(horizontal: false, vertical: true).padding(.top, 10)
    }

    private func twoLines(_ name: String, _ line: String?) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(name).foregroundStyle(Palette.text).lineLimit(1)
            if let line { Text(line).font(.footnote).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true) }
        }
    }

    private func addRow(_ name: String, line: String?, plus: Bool = true, @ViewBuilder face: () -> some View, add: @escaping () -> Void) -> some View {
        Button(action: add) {
            HStack(spacing: 14) {
                face()
                twoLines(name, line)
                Spacer(minLength: 0)
                if plus { Image(systemName: "plus.circle").font(.system(size: 18)).foregroundStyle(Palette.secondary) }
            }
            .frame(minHeight: line == nil ? 48 : 58)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
    }

    /// Somebody picked: what Create gives, and as what. Can ask unless the owner chooses Can work.
    private func pickedRow(_ name: String, key: String, missing: [RoomAgent], @ViewBuilder face: () -> some View, remove: @escaping () -> Void) -> some View {
        let gets = NewGroupLogic.getsLine(missing)
        let role = roles[key] ?? .guest
        return HStack(spacing: 14) {
            HStack(spacing: 14) {
                face()
                twoLines(name, gets)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel([name, gets.map { $0.prefix(1).lowercased() + $0.dropFirst() }, gets == nil ? nil : role.levelTitle.lowercased(), "picked"].compactMap { $0 }.joined(separator: ", "))
            Spacer(minLength: 0)
            if gets != nil {
                DropdownMenu {
                    [InviteRole.guest, .member].map { choice in MenuItem(choice.levelTitle, selected: role == choice) { roles[key] = choice } }
                } label: {
                    HStack(spacing: 4) {
                        Text(role.levelTitle).font(.system(size: 13, weight: .semibold))
                        Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold))
                    }
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 12).frame(minHeight: 30).background(Palette.surface, in: Capsule())
                    .frame(minHeight: 44).contentShape(Rectangle())
                }
                .accessibilityLabel("What \(PersonName.mention(name)) can do")
            }
            IconButton("Remove \(name)", systemImage: "xmark", action: remove)
        }
        .frame(minHeight: gets == nil ? 48 : 58)
    }

    /// Who else is in the room, with no controls: removing, cancelling and giving agents stay in Room info.
    @ViewBuilder private var peopleSection: some View {
        if let group = groupId.flatMap({ model.bots[$0] }), let store = roomPeople, store.showsPeople {
            let agents = RoomPeopleLogic.parts(members: group.members, find: { model.bots[$0] }, outsideName: { _ in "Bot" }).agents
            let people = store.people.people
            let members = RoomPeopleLogic.inTheRoom(stays: store.stays, people: people, agents: agents)
            let invited = RoomPeopleLogic.invitedRows(invites: store.people.invites, people: people, room: group.id, agents: agents)
            VStack(alignment: .leading, spacing: 0) {
                Text("People")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .padding(.bottom, 4)
                personRow("You", trailing: "Owner") {
                    PersonFace(name: "", id: PersonSky.ownerSeed, size: 32, picture: model.picture(model.ownFace(in: group.id, name: ""), in: group.id), sky: model.ownerSky)
                }
                ForEach(members) { person in
                    let missing = RoomPeopleLogic.missing(person, agents: agents)
                    personRow(person.name, trailing: missing.isEmpty ? person.seenLine : RoomPeopleLogic.cantUseLine(missing)) {
                        PersonFace(name: person.name, id: person.seed, size: 32, picture: model.picture(model.face(person.personId, name: person.name, in: group.id), in: group.id), sky: person.sky)
                    }
                }
                ForEach(invited) { item in
                    personRow(item.name, trailing: item.state == .ranOut ? "Invite ran out" : "Invited") { TileIcon(systemName: "person.badge.plus", size: 32) }
                }
                if store.canAddPeople {
                    Button { addingPerson = PersonPreset() } label: {
                        HStack(spacing: 14) {
                            Image(systemName: "plus").font(.system(size: 16)).foregroundStyle(Palette.secondary).frame(width: 32)
                            Text("Add Person").foregroundStyle(Palette.secondary)
                            Spacer(minLength: 0)
                        }
                        .frame(minHeight: 48)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(PressScale())
                }
                if !(members.isEmpty && invited.isEmpty) {
                    Text(RoomPeopleStore.joiningNote(project: group.project))
                        .font(.caption)
                        .foregroundStyle(Palette.tertiary)
                        .padding(.top, 10)
                }
            }
        }
    }

    private func personRow(_ name: String, trailing: String, @ViewBuilder face: () -> some View) -> some View {
        HStack(spacing: 14) {
            face()
            Text(name).foregroundStyle(Palette.text).lineLimit(1)
            Spacer(minLength: 0)
            if !trailing.isEmpty { Text(trailing).font(.subheadline).foregroundStyle(Palette.secondary) }
        }
        .frame(minHeight: 48)
    }

    /// "Alice, Bob" when no name is typed; a new group of one agent is not just that agent's name.
    private var defaultName: String {
        let names = picked.map(\.name)
        return names.isEmpty ? "Name" : isNew ? NewGroupLogic.suggestedName(names) : names.joined(separator: ", ")
    }

    private func toggle(_ id: String) {
        withAnimation(Motion.layout) {
            if members.contains(id) { members.removeAll { $0 == id } } else { members.append(id) }
        }
        query = ""
    }

    /// A member or candidate: avatar, name, and a trailing control (Grok Bot's member list).
    private func memberRow(_ bot: Bot, dimmed: Bool = false, @ViewBuilder trailing: () -> some View) -> some View {
        HStack(spacing: 14) {
            CharacterAvatar(bot: bot, size: 32, animated: false)
            Text(bot.name).foregroundStyle(dimmed ? Palette.secondary : Palette.text).lineLimit(1)
            Spacer(minLength: 0)
            trailing()
        }
        .frame(minHeight: 48)
        .contentShape(Rectangle())
    }

    private func save() {
        saving = true
        error = nil
        let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = typed.isEmpty ? defaultName : typed
        let about = about.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                if let groupId {
                    var draft = GroupDraft(name: finalName, description: about, members: members, labels: RoomLabels.parse(labels))
                    draft.id = groupId
                    draft.pinned = model.bots[groupId]?.pinned
                    try await model.updateGroup(draft)
                } else {
                    // Read before the wait: the group gets the people that were picked when Create was pressed.
                    let (people, agents, roles, link) = (chosen, newParts.agents, roles, linkPicked)
                    if withPeople { request = .next(request, members: members, name: finalName) }
                    let group = try await model.createGroup(name: finalName, description: about, members: members, labels: RoomLabels.parse(labels), requestId: withPeople ? request?.id : nil)
                    if !people.isEmpty || link {
                        model.startNewGroup(group.id, people: people, agents: agents, roles: roles, link: link ? roles[Self.newPersonKey] ?? .guest : nil)
                    }
                }
                dismiss()
            } catch {
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }
}
