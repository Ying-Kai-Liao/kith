import KithKit

/// Messages the host holds (`data.send`): it lost them before the agent surely had them. Only a person's tap sends one
/// again, through the host's `retrySend`: never `send`, the offline mailbox or a local row.
extension BotStore {
    /// An invited person retries their own message only, and sees `clientNonce` on their own alone (see `Entry.postingPerson`).
    func mayRetrySend(_ entry: Entry) -> Bool {
        entry.data.send != nil && (isOwner || entry.data.clientNonce != nil)
    }

    func isRetryingSend(_ entry: Entry) -> Bool {
        entry.data.send.map { retryingSends.contains($0.group) } ?? false
    }

    public func retrySend(_ entry: Entry) {
        // The row as it is now: one already sent again, here or on another device, has nothing to ask for.
        guard let now = entries[entry.botId]?.first(where: { $0.id == entry.id }), mayRetrySend(now),
              let group = now.data.send?.group, retryingSends.begin(group) else { return }
        Task {
            defer { retryingSends.end(group) }
            do {
                // `upsert` drops an answer older than what the live events already brought.
                if let answer = try await withLink({ try await $0.retrySend(botId: now.botId, entryId: now.id) }) { upsert(answer) }
            } catch {
                lastError = error.localizedDescription
            }
        }
    }
}
