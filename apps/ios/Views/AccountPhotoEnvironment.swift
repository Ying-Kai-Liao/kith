import SwiftUI

/// Hands the account's photo to the Kit views that show "you" (`YouFace`). Reads it here, inside the body, so a
/// photo that changes while the sheet is open reaches those views.
struct AccountPhotoEnvironment<Content: View>: View {
    @Environment(AccountSession.self) private var account
    @ViewBuilder let content: Content

    var body: some View {
        content.environment(\.accountPhotoURL, account.avatarURL)
    }
}
