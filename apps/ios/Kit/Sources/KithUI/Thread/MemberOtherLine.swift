import KithKit
import SwiftUI

/// Somebody else's line in her group (the owner's, `them('kai', ...)` in the prototype): their face and name over a
/// left-hand bubble.
struct MemberOtherLine: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        let name = entry.data.sender?.name ?? model.groupOwner(entry.botId)
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                PersonFace(name: name, id: "owner", size: 24)
                Text(name).kithText(.agentName).foregroundStyle(Palette.ink)
            }
            Text(entry.data.text ?? "").kithText(.body).foregroundStyle(Palette.ink)
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
