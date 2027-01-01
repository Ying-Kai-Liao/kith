import KithKit
import SwiftUI

// The owner's side of a guest's own accounts (design: guest-accounts/design.md, "Kai (owner)"): the switch row in the
// share sheet and the one-share page. Kai never sees the guest's email: only the service and the agent.

/// "Can use Ben's accounts" with its ink switch, the privacy line while it is on, and the ask before turning it off while the
/// guest is using an account.
public struct GuestAccountsToggle: View {
    let personName: String
    let agentName: String
    let computer: String
    let isOn: Bool
    /// The services the guest is using through this agent; turning off asks first when there are any.
    let inUse: [OwnService]
    var enabled = true
    let set: (Bool) -> Void
    @State private var confirming: Bool

    /// `confirming` starts the ask open (the screenshots).
    public init(personName: String, agentName: String, computer: String, isOn: Bool, inUse: [OwnService] = [], enabled: Bool = true,
                confirming: Bool = false, set: @escaping (Bool) -> Void) {
        _confirming = State(initialValue: confirming)
        self.personName = personName
        self.agentName = agentName
        self.computer = computer
        self.isOn = isOn
        self.inUse = inUse
        self.enabled = enabled
        self.set = set
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            SettingToggleRow(OwnAccountWords.switchTitle(personName), subtitle: OwnAccountWords.switchSubtitle, icon: "person",
                             isOn: Binding(get: { isOn }, set: { on in
                                 if !on, !inUse.isEmpty { confirming = true } else { set(on) }
                             }))
                .disabled(!enabled)
            if isOn {
                PageFooter(OwnAccountWords.privacy(person: personName, agent: agentName, computer: computer))
            }
        }
        .kithDialog(OwnAccountWords.turnOffTitle(person: personName, agent: agentName), isPresented: $confirming,
                    message: OwnAccountWords.turnOffMessage(person: personName, agent: agentName, service: inUse.first?.name ?? "Google Drive")) {
            [DialogAction("Turn off", destructive: true) { set(false) }]
        }
    }
}

/// One share of one agent with one person: what they can do, their accounts, and the end of the share. Replaces the
/// Can ask / Can work / Stop sharing menu.
public struct GuestSharePage: View {
    let personName: String
    let personId: String
    /// The host's person id, for the switch (the face is drawn from `personId`).
    let hostPerson: String
    let agent: String
    let agentName: String
    let level: ShareLevel
    let added: String?
    let computer: String
    let model: GuestAccountsModel
    let routines: GuestRoutinesModel
    let setLevel: (ShareLevel) -> Void
    let stop: () -> Void
    let back: () -> Void
    /// The page this one came from, for the back button ("Share designer", "People").
    var backLabel: String?
    var confirming = false
    /// Stop sharing is reading the routine count, or is under way: a second press does nothing.
    @State private var stopping = false
    @State private var ask: GuestRoutinesModel.StopQuestion?
    @State private var asking: Bool

    /// `stopQuestion` starts the ask before Stop sharing open (the screenshots).
    public init(personName: String, personId: String, hostPerson: String, agent: String, agentName: String, level: ShareLevel, added: String?,
                computer: String, model: GuestAccountsModel, routines: GuestRoutinesModel, backLabel: String? = nil, confirming: Bool = false,
                stopQuestion: GuestRoutinesModel.StopQuestion? = nil,
                setLevel: @escaping (ShareLevel) -> Void, stop: @escaping () -> Void, back: @escaping () -> Void) {
        self.backLabel = backLabel
        self.confirming = confirming
        self.personName = personName
        self.personId = personId
        self.hostPerson = hostPerson
        self.agent = agent
        self.agentName = agentName
        self.level = level
        self.added = added
        self.computer = computer
        self.model = model
        self.routines = routines
        _ask = State(initialValue: stopQuestion)
        _asking = State(initialValue: stopQuestion != nil)
        self.setLevel = setLevel
        self.stop = stop
        self.back = back
    }

    /// The person inside a sentence or a switch, where "A guest" would read as a name.
    private var mention: String { PersonName.mention(personName) }

    public var body: some View {
        PageScroll {
            HStack(spacing: 14) {
                PersonFace(name: personName, id: personId, size: 64)
                VStack(alignment: .leading, spacing: 2) {
                    Text(PersonName.title(personName)).font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
                    Text([agentName, added].compactMap { $0 }.joined(separator: " · ")).font(.subheadline).foregroundStyle(Palette.secondary)
                }
            }
            PageSection("Can do") {
                PageGrid {
                    levelRow(.chat, "bubble.left", "Chat and ask")
                    levelRow(.work, "bolt", "Also starts tasks")
                    if let row = routines.row(agent: agent, person: hostPerson) {
                        GuestRoutinesToggle(personName: mention, isOn: row.on, enabled: !routines.busy,
                                            stopped: routines.stoppedLine(agent: agent, person: hostPerson, name: mention),
                                            error: routines.error(agent: agent, person: hostPerson)) { on in
                            Task { await routines.set(on, agent: agent, person: hostPerson, name: mention, computer: computer) }
                        }
                    }
                }
            }
            if !model.unsupported {
                PageSection("\(OwnAccountWords.possessive(PersonName.sentence(personName))) accounts") {
                    GuestAccountsToggle(personName: mention, agentName: agentName, computer: computer,
                                        isOn: model.isOn(agent: agent, person: hostPerson),
                                        inUse: model.services(agent: agent, person: hostPerson), enabled: !model.busy, confirming: confirming) { on in
                        Task { await model.set(on, agent: agent, person: hostPerson) }
                    }
                    ForEach(model.services(agent: agent, person: hostPerson), id: \.connector) { service in
                        PageRow(title: service.name, subtitle: "\(PersonName.sentence(personName)) chose it for \(agentName)") { OwnServiceLogo(service: service) }
                    }
                    if let error = model.error { PageErrorLine(error) }
                }
            }
            Button(action: stopSharing) {
                Text("Stop sharing \(agentName)").font(.body.weight(.semibold)).foregroundStyle(Palette.danger)
                    .frame(maxWidth: .infinity, minHeight: 48).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(stopping)
            .kithDialog(GuestRoutineWords.stopTitle(person: mention, agent: agentName), isPresented: $asking,
                        message: ask.map { GuestRoutineWords.stopMessage($0, person: mention, agent: agentName) } ?? "") {
                [DialogAction("Stop sharing", destructive: true) { stopping = true; stop() }]
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ScreenHeader { BackButton(label: backLabel, action: back) } title: { EmptyView() } trailing: { EmptyView() }
        }
        .background(Palette.background)
        .task {
            async let accounts: Void = model.load()
            await routines.load(agent: agent)
            await accounts
        }
    }

    private func stopSharing() {
        stopping = true
        Task {
            guard let question = await routines.stopQuestion(agent: agent, person: hostPerson) else { return stop() }
            ask = question
            asking = true
            stopping = false
        }
    }

    private func levelRow(_ row: ShareLevel, _ icon: String, _ detail: String) -> some View {
        PageRow(title: row.title, subtitle: detail, trailing: row == level ? .done(label: "Current") : .none, open: { if row != level { setLevel(row) } }) {
            TileIcon(systemName: icon)
        }
    }
}
