import KithKit
import SwiftUI

/// What a person or an outside bot typed: web addresses as links, and in a group with people the names @'d in bold with
/// the reader's own tinted. Nothing else is read into the words.
struct MentionText: View {
    let text: String
    let room: String
    /// False for an outside bot's post, where only links count.
    var mentions = true
    @Environment(BotStore.self) private var model
    @Environment(\.accountName) private var accountName

    var body: some View {
        let names = mentions && text.contains("@") && model.hasPeople(room) ? model.mentionNames(room, ownName: accountName) : []
        let links = MessageLinks.find(text)
        if names.isEmpty, links.isEmpty {
            Text(text)
        } else {
            let tinted = !names.isEmpty && Mentions.parts(text, names: names).contains { $0.mark == .you }
            MarkedText(text: words(links: links, names: names), tinted: tinted)
        }
    }

    private func words(links: [MessageLinks.Link], names: [Mentions.Name]) -> Text {
        var out = Text(verbatim: "")
        func typed(_ piece: Substring) {
            for part in Mentions.parts(String(piece), names: names) {
                var run = AttributedString(part.text)
                if part.mark != nil { run.font = KithFonts.inter(KithText.body.size, semibold: true, relativeTo: KithText.body.style) }
                out = out + MessageText.run(run, you: part.mark == .you)
            }
        }
        // Links first: an "@" inside an address is part of it.
        var from = text.startIndex
        for link in links {
            typed(text[from ..< link.range.lowerBound])
            var run = AttributedString(link.text)
            run.link = link.url
            out = out + MessageText.run(run)
            from = link.range.upperBound
        }
        typed(text[from...])
        return out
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
