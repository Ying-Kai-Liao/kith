import KithKit
import KithUI
import SwiftUI

/// Someone who joined by invite before the app asked for a name gets the same sheet, and may skip it. Skip and swiping
/// the sheet down are remembered for that account on this device; a name is still required to join another invite.
struct NamePrompt: ViewModifier {
    let app: AppStore
    @State private var asking = false
    /// The account the open sheet asks.
    @State private var askedID: String?
    @State private var changingPhoto = false
    /// The accounts already asked, for the life of the process.
    @MainActor private static var asked: Set<String> = []

    private var account: AccountSession { app.account }

    /// What can turn the question on: who is signed in, whether they joined someone's computer, and no invite open.
    private var key: String { "\(account.userID ?? "")|\(app.accounts.memberComputers.isEmpty)|\(app.inviteJoin == nil)" }

    func body(content: Content) -> some View {
        content
            .task(id: key) { await check() }
            .kithSheet(isPresented: swipeable) {
                sheet.environment(account).tint(Palette.accent)
            }
    }

    private func check() async {
        #if DEBUG
        if DemoScreens.active { return }
        #endif
        guard due, let id = account.userID else { return }
        // Another device may have named the account. When that can't be read, don't ask on what may be old.
        guard await account.refreshUser() else { return }
        guard due, account.userID == id else { return }
        Self.asked.insert(id)
        askedID = id
        asking = true
    }

    private var due: Bool {
        guard let id = account.userID, !Self.asked.contains(id), !SharedStore.Context(accountID: id).nameAskSkipped,
              app.inviteJoin == nil else { return false }
        return !app.accounts.memberComputers.isEmpty && account.needsName
    }

    /// The sheet writes `false` here only when the person swipes it down; a save closes it by setting `asking`.
    private var swipeable: Binding<Bool> {
        Binding(get: { asking }, set: { if !$0 { skip() } })
    }

    private func skip() {
        if let askedID { SharedStore.Context(accountID: askedID).nameAskSkipped = true }
        asking = false
    }

    private var sheet: some View {
        // Whose it is, from a room this person is in, when the computer has answered.
        let room = app.accounts.memberComputers.compactMap { app.accounts.store(for: $0)?.myRooms.values.first }.first
        let owner = PersonName.usable(room?.ownerName)
        let photos = room?.photos == true
        return NameStepView(subtitle: NameStepWords.subtitle(owner: owner, room: room?.name, photos: photos), button: "Save",
                            footer: NameStepWords.email(owner: owner), photos: photos, photo: account.ownPhotoURL, seed: account.userID ?? "you",
                            changePhoto: { changingPhoto = true },
                            save: { name in
                                guard await account.setName(name) else { return false }
                                // The line under the title said the group sees the photo.
                                if NameStepWords.saysPhoto(room: room?.name, photos: photos), let askedID {
                                    SharedStore.Context(accountID: askedID).photoTold = true
                                }
                                asking = false
                                // Any signed-in call makes the cloud read the new name soon.
                                Task { _ = try? await app.cloud?.computers() }
                                return true
                            },
                            skip: skip)
            .sheet(isPresented: $changingPhoto) { ProfileImagePicker().environment(account) }
    }
}

#if DEBUG
/// The `invitee-name`, `invitee-name-filled`, `invitee-name-skip` and `invitee-name-no-photos` shots: nothing is saved.
struct DemoNameStep: View {
    let screen: String

    var body: some View {
        let skippable = screen == "invitee-name-skip"
        let photos = screen != "invitee-name-no-photos"
        NameStepView(subtitle: NameStepWords.subtitle(owner: "Rowan", room: "Spring menu", photos: photos),
                     button: skippable ? "Save" : NameStepWords.join(room: "Spring menu"),
                     footer: NameStepWords.email(owner: "Rowan"), photos: photos, name: screen == "invitee-name-filled" || !photos ? "Ada Whitlock" : "",
                     changePhoto: {}, save: { _ in false }, skip: skippable ? {} : nil)
    }
}
#endif
