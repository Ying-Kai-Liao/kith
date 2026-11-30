import KithKit

extension BotStore {
    /// How a prompter is named on a line: an agent by the name this app knows it by, the rest by what the host stamped.
    var promptNames: PromptNames {
        PromptNames(resolve: { [self] prompter in
            guard let id = prompter.name, !id.isEmpty else { return nil }
            return prompter.kind == "agent" ? (bots[id] == nil ? nil : authorName(id)) : nil
        }, peer: { [self] in authorName($0) })
    }
}
