import KithKit
import KithUI
import SwiftUI

/// Someone who joined by invite before the app asked for a name gets the same sheet once, and may skip it: not again
/// while the app stays running.
struct NamePrompt: ViewModifier {
    let app: AppStore
    @State private var asking = false
    @State private var changingPhoto = false
    /// The accounts already asked, for the life of the process.
    @MainActor private static var asked: Set<String> = []

    private var account: AccountSession { app.account }

    /// What can turn the question on: who is signed in, whether they joined someone's computer, and no invite open.
    private var key: String { "\(account.userID ?? "")|\(app.accounts.memberComputers.isEmpty)|\(app.inviteJoin == nil)" }

    func body(content: Content) -> some View {
        content
            .task(id: key) { await check() }
            .kithSheet(isPresented: $asking) {
                sheet.environment(account).tint(Palette.accent)
            }
    }

    private func check() async {
        #if DEBUG
        if DemoScreens.active { return }
        #endif
        guard due, let id = account.userID else { return }
        await account.refreshUser()
        guard due, account.userID == id else { return }
        Self.asked.insert(id)
        asking = true
    }

    private var due: Bool {
        guard let id = account.userID, !Self.asked.contains(id), app.inviteJoin == nil else { return false }
        return !app.accounts.memberComputers.isEmpty && account.needsName
    }

    private var sheet: some View {
        // Whose it is, from a room this person is in, when the computer has answered.
        let room = app.accounts.memberComputers.compactMap { app.accounts.store(for: $0)?.myRooms.values.first }.first
        let owner = PersonName.usable(room?.ownerName)
        return NameStepView(subtitle: NameStepWords.subtitle(owner: owner, room: room?.name), button: "Save",
                            footer: NameStepWords.email(owner: owner), photo: account.ownPhotoURL,
                            changePhoto: { changingPhoto = true },
                            save: { name in
                                guard await account.setName(name) else { return false }
                                asking = false
                                // Any signed-in call makes the cloud read the new name soon.
                                Task { _ = try? await app.cloud?.computers() }
                                return true
                            },
                            skip: { asking = false })
            .sheet(isPresented: $changingPhoto) { ProfileImagePicker().environment(account) }
    }
}

#if DEBUG
/// The `invitee-name`, `invitee-name-filled` and `invitee-name-skip` shots: nothing is saved.
struct DemoNameStep: View {
    let screen: String

    var body: some View {
        let skippable = screen == "invitee-name-skip"
        NameStepView(subtitle: NameStepWords.subtitle(owner: "Rowan", room: "Spring menu"),
                     button: skippable ? "Save" : NameStepWords.join(room: "Spring menu"),
                     footer: NameStepWords.email(owner: "Rowan"), name: screen == "invitee-name-filled" ? "Ada Whitlock" : "",
                     changePhoto: {}, save: { _ in false }, skip: skippable ? {} : nil)
    }
}
#endif
