import CoreImage.CIFilterBuiltins
import KithKit
import SwiftUI
import UIKit

/// Adding a person to a group room: Someone new, or one already invited, with the room's agents each at Can ask or Can
/// work. Makes a one-time invite (7 days, for this computer) and shows its link and QR code. Sharing one agent is the
/// Share sheet's; this sheet needs `prefill` to carry the room.
public struct InviteSheet: View {
    let store: BotStore
    @State private var model: InviteSheetModel

    /// `people` is the caller's list when it has one; without it the sheet reads its own.
    public init(store: BotStore, people: PeopleStore? = nil, prefill: InvitePrefill = InvitePrefill(), created: CreatedInvite? = nil) {
        self.store = store
        let people = people ?? PeopleStore(store: store)
        _model = State(initialValue: InviteSheetModel(people: people, offered: Self.offered(on: store, plus: prefill.agents.keys),
                                                      rooms: Self.rooms(on: store), prefill: prefill, online: store.client != nil, created: created))
    }

    /// The agents on the computer an invite can offer: the owner's own hq agents, never an invited person's chat.
    static func offered(on store: BotStore, plus extra: some Sequence<String>) -> [RoomAgent] {
        var names: [String: String] = [:]
        for bot in store.bots.values.sorted(by: { $0.id < $1.id }) { if let id = bot.hqAgent, !id.isEmpty { names[id] = bot.name } }
        for id in extra where names[id] == nil { names[id] = id }
        return names.map { RoomAgent(id: $0.key, name: $0.value) }.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    static func rooms(on store: BotStore) -> [InviteSheetModel.Room] {
        store.inviteRooms.map { InviteSheetModel.Room(id: $0.id, name: $0.name, agents: $0.agents) }
    }

    public var body: some View {
        Group {
            if let done = model.updated {
                CardForm {
                    CardSection {
                        Label {
                            Text("Added \(model.people.person(done)?.name ?? model.who).").foregroundStyle(Palette.text)
                        } icon: { DoneMark() }
                    }
                }
            } else if let made = model.created {
                InviteLinkView(invite: made, name: model.people.person(made.personId ?? "")?.name ?? model.who, joins: model.joinsLine)
            } else {
                form
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader(model.updated != nil ? "Added" : model.created == nil ? "Add to group" : "Invite ready") }
        .task {
            await model.people.load()
            await store.refreshAllRoomPeople()
            model.rooms = Self.rooms(on: store)
        }
        .onChange(of: store.client == nil) { _, offline in model.online = !offline }
    }

    private var form: some View {
        CardForm {
            CardSection("Who") {
                Text(model.who).foregroundStyle(Palette.text)
            }
            CardSection("Share agents", footer: model.offered.isEmpty ? "No agents on this computer yet." : nil) {
                ForEach(model.offered) { agent in agentRow(agent) }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            // Pinned so it stays in reach when the agent list makes the form long.
            VStack(spacing: 10) {
                if !model.online {
                    Text("This computer is offline. Connect to it to make an invite.").font(.footnote).foregroundStyle(Palette.secondary)
                }
                if let block = model.roomBlock {
                    Text("\(block). Switch it on to add.").font(.footnote).foregroundStyle(Palette.secondary)
                }
                if let error = model.people.error {
                    Text(error).font(.footnote).foregroundStyle(Palette.danger)
                }
                Button { Task { await model.create() } } label: {
                    ZStack {
                        Text(model.joined ? "Add" : "Create invite").opacity(model.people.busy ? 0 : 1)
                        if model.people.busy { Spinner(size: 18) }
                    }
                    .frame(maxWidth: .infinity, minHeight: 28)
                }
                .buttonStyle(.primary)
                .disabled(!model.canCreate)
            }
            .padding(.horizontal, 16).padding(.top, 10).padding(.bottom, 8)
            .background(Palette.background)
        }
    }

    @ViewBuilder private func face(_ agent: RoomAgent) -> some View {
        if let bot = store.bots.values.first(where: { $0.hqAgent == agent.id }) {
            BotAvatar(bot: bot, size: KithSize.botAvatarTopBar)
        } else {
            BotAvatar(portrait: nil, id: agent.id, size: KithSize.botAvatarTopBar)
        }
    }

    private func agentRow(_ agent: RoomAgent) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Toggle(isOn: Binding(get: { model.roles[agent.id] != nil }, set: { model.setAgent(agent.id, on: $0) })) {
                HStack(spacing: 10) {
                    face(agent)
                    Text(agent.name)
                }
            }
            .toggleStyle(.kith)
            .disabled(model.isHeld(agent.id))
            if let role = model.roles[agent.id] {
                SegmentedChoice(selection: Binding(get: { role }, set: { model.roles[agent.id] = $0 }),
                                options: [InviteRole.guest, .member].map { ($0, $0.levelTitle) })
                Text(role == .member ? "Can make changes." : "Answers, and asks you before changing anything.")
                    .font(.footnote).foregroundStyle(Palette.secondary)
                if model.isHeld(agent.id) {
                    Text("\(model.who) has \(agent.name) already.").font(.footnote).foregroundStyle(Palette.secondary)
                }
            }
        }
    }
}

/// The link, to copy or share, and a QR code; the words the owner passes on with it.
public struct InviteLinkView: View {
    let invite: CreatedInvite
    let name: String
    /// "Mia joins Studio when Mia accepts." when the invite adds the person to rooms.
    var joins: String?
    /// Share or Copy was pressed.
    var onUsed: () -> Void = {}
    @State private var copied = false

    public init(invite: CreatedInvite, name: String, joins: String? = nil, onUsed: @escaping () -> Void = {}) {
        self.onUsed = onUsed
        self.invite = invite
        self.name = name
        self.joins = joins
    }

    public var body: some View {
        CardForm {
            if let code = QRCode.image(for: invite.link) {
                Image(uiImage: code)
                    .interpolation(.none)
                    .resizable()
                    .scaledToFit()
                    .frame(width: 220, height: 220)
                    .padding(12)
                    .background(Color.white, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .frame(maxWidth: .infinity)
                    .accessibilityLabel("QR code of the invite link")
            }
            VStack(spacing: 4) {
                Text("Invite for \(name)").font(.headline).foregroundStyle(Palette.text)
                Text("Works once, for 7 days.").font(.footnote).foregroundStyle(Palette.secondary)
                if let joins { Text(joins).font(.footnote).foregroundStyle(Palette.secondary) }
            }
            .frame(maxWidth: .infinity)
            .multilineTextAlignment(.center)
            ShareLink(item: invite.link) {
                Label("Share link", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity, minHeight: 28)
            }
            .buttonStyle(.primary)
            .simultaneousGesture(TapGesture().onEnded(onUsed))
            CardSection(footer: "Sign-in uses Google, Apple or GitHub.") {
                Button {
                    UIPasteboard.general.string = invite.link
                    copied = true
                    onUsed()
                } label: {
                    Label(copied ? "Copied" : "Copy link", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .foregroundStyle(Palette.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain)
                Text(invite.link)
                    .font(.system(.caption, design: .monospaced))
                    .foregroundStyle(Palette.secondary)
                    .textSelection(.enabled)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}

private enum QRCode {
    static func image(for text: String) -> UIImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage else { return nil }
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        guard let cg = CIContext().createCGImage(scaled, from: scaled.extent) else { return nil }
        return UIImage(cgImage: cg)
    }
}
