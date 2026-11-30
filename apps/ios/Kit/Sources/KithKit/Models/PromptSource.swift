import Foundation

/// Who started a user entry: the owner themselves, someone or something else, or not known.
public enum PromptSource: Equatable, Sendable {
    /// `app` or `terminal`: the owner's own words.
    case own
    /// `manager`, `schedule`, `agent` or `person`: not the owner's words.
    case others
    /// No prompter, or one this app does not know (an old entry, an invitee's view, an optimistic local send): shown as the owner's.
    case unknown
}

public extension EntryPrompter {
    var source: PromptSource {
        switch kind {
        case "app", "terminal": .own
        case "manager", "schedule", "agent", "person": .others
        default: .unknown
        }
    }
}

public extension Entry {
    /// The prompter the host stamped, or, for an entry from before it did, the schedule its thread says started it
    /// (`originLabel` "scheduled: <job>"). `thread` is the summary of the thread this entry roots or belongs to; it
    /// defaults to the entry's own.
    func resolvedPrompter(thread: ThreadSummary? = nil) -> EntryPrompter? {
        if let prompter = data.prompter { return prompter }
        let prefix = "scheduled:"
        guard let label = (thread ?? data.thread)?.originLabel?.trimmingCharacters(in: .whitespacesAndNewlines),
              label.hasPrefix(prefix) else { return nil }
        let job = label.dropFirst(prefix.count).trimmingCharacters(in: .whitespaces)
        return job.isEmpty ? nil : EntryPrompter(kind: "schedule", name: job)
    }

    /// Who started this user entry. Not meaningful for other kinds (they answer `.unknown`).
    func promptSource(thread: ThreadSummary? = nil) -> PromptSource {
        guard kind == "user" else { return .unknown }
        return resolvedPrompter(thread: thread)?.source ?? .unknown
    }
}
