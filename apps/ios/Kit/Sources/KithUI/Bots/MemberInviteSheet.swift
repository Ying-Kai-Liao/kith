import KithKit
import SwiftUI

/// "Invite someone" from an invited person's + sheet (designer 12-04): a name, an optional phone or email, and Ask <owner>. It only
/// asks: the owner decides in his Feed, and sends the invite himself. Send is off while it is on its way, so a double tap asks once.
struct MemberInviteSheet: View {
    let roomId: String
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var contact = ""
    @State private var sending = false
    @State private var problem: String?
    /// Set once the host took it: `repeat` says the same name was already waiting.
    @State private var sent: RoomInviteSent?
    @FocusState private var focus: Field?

    private enum Field { case name, contact }

    private var owner: String { model.groupOwner(roomId) }

    var body: some View {
        if let sent { confirmation(sent) } else { form }
    }

    private func confirmation(_ sent: RoomInviteSent) -> some View {
        let who = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return CardForm {
            CardSection(footer: "\(owner) decides. The group shows when \(owner) answers.") {
                Label {
                    Text(sent == .alreadyAsked ? "You already asked \(owner) to let \(who) in." : "Asked \(owner) to let \(who) in.").foregroundStyle(Palette.text)
                } icon: { DoneMark() }
                    .frame(minHeight: 44, alignment: .leading)
            }
            Button { dismiss() } label: {
                Text("Done").font(.body.weight(.semibold)).foregroundStyle(Palette.accent).frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.plain)
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Invite someone") }
    }

    private var form: some View {
        CardForm {
            CardSection("Name", footer: RoomInviteLogic.footer(owner: owner, name: name)) {
                TextField("Who is it?", text: $name)
                    .textInputAutocapitalization(.words)
                    .submitLabel(.next)
                    .focused($focus, equals: .name)
                    .onSubmit { focus = .contact }
                    .frame(minHeight: 44)
            }
            CardSection("Phone or email") {
                TextField("Optional", text: $contact)
                    .textInputAutocapitalization(.never)
                    .keyboardType(.emailAddress)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .focused($focus, equals: .contact)
                    .frame(minHeight: 44)
            }
            if let problem {
                Text(problem).font(.footnote).foregroundStyle(Palette.danger).fixedSize(horizontal: false, vertical: true)
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Invite someone") }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            Button { Task { await send() } } label: {
                ZStack {
                    Text("Ask \(owner)").opacity(sending ? 0 : 1)
                    if sending { Spinner(size: 18) }
                }
                .frame(maxWidth: .infinity, minHeight: 28)
            }
            .buttonStyle(.primary)
            .disabled(!RoomInviteLogic.canSend(name: name) || sending || model.isOffline)
            .padding(.horizontal, 16).padding(.top, 10).padding(.bottom, 8)
            .background(Palette.background)
        }
        .onAppear { focus = .name }
    }

    private func send() async {
        guard !sending else { return }
        sending = true
        problem = nil
        defer { sending = false }
        #if DEBUG
        if DemoScreens.isInvitee { sent = .asked; return }
        #endif
        switch await model.proposeRoomInvite(name: name, contact: contact, in: roomId) {
        case let .refused(words): problem = words
        case let result: sent = result
        }
    }
}
