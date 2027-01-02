import KithKit
import SwiftUI

/// Above the box of a group just made with people: who isn't in yet, with Try again, or the link nobody has. And the new
/// person's link over the chat.
struct NewGroupCard: View {
    let group: Bot
    @Bindable var made: NewGroupStore
    @Environment(BotStore.self) private var model

    var body: some View {
        // Always a view, so the link's sheet has something to hang on while there is no card.
        VStack(spacing: 0) {
            if let card = made.card {
                box(title: card.title, lines: card.lines, action: made.busy ? "Trying…" : "Try again", run: { Task { await made.run() } }, close: made.dismiss) {
                    if let first = made.people.first(where: { $0.failed != nil }) {
                        PersonFaceButton(face: model.face(first.personId, name: first.name, in: group.id), room: group.id, size: 32)
                    } else {
                        linkIcon
                    }
                }
                .disabled(made.busy)
            } else if made.linkWaiting != nil {
                box(title: "Nobody has the link yet", lines: ["It works once, for 7 days."], action: "Show link", run: { made.showingLink = true }, close: made.finishLink) { linkIcon } // pronoun-ok: the link
            }
        }
        .animation(Motion.layout, value: made.card)
        .onChange(of: made.card) { _, card in
            if let card { AccessibilityNotification.Announcement(([card.title] + card.lines).joined(separator: ". ")).post() }
        }
        .kithSheet(isPresented: $made.showingLink) {
            if let invite = made.invite {
                InviteLinkView(invite: invite, name: "a new person", joins: NewGroupLogic.linkJoins(group: group.name, agents: agents), onUsed: made.finishLink)
                    .background(Palette.background)
                    .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Invite ready") }
            }
        }
    }

    private var agents: [RoomAgent] {
        RoomPeopleLogic.parts(members: group.members, find: { model.bots[$0] }, outsideName: { _ in "Bot" }).agents
    }

    private var linkIcon: some View {
        Image(systemName: "link").font(.system(size: 15)).foregroundStyle(Palette.muted).frame(width: 32, height: 32)
    }

    private func box(title: String, lines: [String], action: String, run: @escaping () -> Void, close: @escaping () -> Void, @ViewBuilder face: () -> some View) -> some View {
        HStack(alignment: .top, spacing: 12) {
            face()
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.ink)
                ForEach(lines, id: \.self) { Text($0).font(.system(size: 13)).foregroundStyle(Palette.muted) }
                Button(action: run) {
                    Text(action).font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.background)
                        .padding(.horizontal, 14).frame(minHeight: 34).background(Palette.ink, in: Capsule())
                        .frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.top, 4)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            IconButton("Close", systemImage: "xmark", action: close)
        }
        .padding(.leading, 14).padding(.vertical, 10)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}
