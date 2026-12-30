import KithKit

extension BotStore {
    /// How a prompter is named on a line: an agent by the name this app knows it by, the rest by what the host stamped.
    var promptNames: PromptNames {
        PromptNames(resolve: { [self] prompter in
            guard let id = prompter.name, !id.isEmpty else { return nil }
            switch prompter.kind {
            case "agent": return bots[id] == nil ? nil : authorName(id)
            case "person": return knownPersonName(id)
            default: return nil
            }
        }, peer: { [self] in authorName($0) })
    }

    /// The other person who posted this; nil for anything else (see `Entry.postingPerson`).
    func postingPerson(of entry: Entry) -> PostingPerson? {
        entry.postingPerson(invitee: myRooms[entry.botId] != nil, owner: groupOwner(entry.botId), known: knownPersonName)
    }

    /// Whether the reader said this: a user entry that is not an outside bot's, another person's or a prompt (the order
    /// `ChatRow` draws them by).
    func isOwnMessage(_ entry: Entry) -> Bool {
        entry.kind == "user" && !entry.isRoomBotPost && postingPerson(of: entry) == nil && entry.promptSource() != .others
    }

    /// The name a user entry that is not one's own is credited to, when its sender says: an outside bot or another person.
    func speakerName(of entry: Entry) -> String? {
        if entry.isRoomBotPost { return entry.data.roomBot?.name.flatMap { $0.isEmpty ? nil : $0 } ?? "Bot" }
        return postingPerson(of: entry)?.name
    }
}
