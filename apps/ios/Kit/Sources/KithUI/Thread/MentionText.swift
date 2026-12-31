import KithKit
import SwiftUI

/// What a person typed, with the group's people and agents bold where they are @'d and the reader's own name tinted.
/// Outside a group with people it is the text as typed.
struct MentionText: View {
    let text: String
    let room: String
    @Environment(BotStore.self) private var model
    @Environment(\.accountName) private var accountName

    var body: some View {
        guard model.hasPeople(room), text.contains("@") else { return Text(text) }
        var out = AttributedString()
        for part in Mentions.parts(text, names: model.mentionNames(room, ownName: accountName)) {
            var run = AttributedString(part.text)
            if part.mark != nil { run.font = KithFonts.inter(KithText.body.size, semibold: true, relativeTo: KithText.body.style) }
            if part.mark == .you { run.backgroundColor = Palette.ink.opacity(0.09) }
            out.append(run)
        }
        return Text(out)
    }
}

extension BotStore {
    /// Everyone and every agent the group lists, for marking "@Name". `ownName` is the signed-in account's, which is
    /// how the owner is known to the people invited.
    func mentionNames(_ room: String, ownName: String?) -> [Mentions.Name] {
        if let mine = myRooms[room] {
            let people = (mine.members ?? []).map { Mentions.Name($0.name, you: $0.you) }
            return people + MemberRoomLogic.agentNames(mine).map { Mentions.Name($0) }
        }
        let agents = (bots[room]?.members ?? []).compactMap { bots[$0]?.name }
        let owner = ownName.map { [Mentions.Name($0, you: true)] } ?? []
        return owner + roomPeopleNames(room).map { Mentions.Name($0) } + agents.map { Mentions.Name($0) }
    }
}
