import KithKit
import SwiftUI

/// The `-kithDemoScreens follow-up-chip` shot: a promise with a coming chip, one with a done chip, and the fired
/// reply opening with the "Follow-up" line that quotes its promise. Fixed data, no host: the directory is seeded.
public struct FollowUpChipDemo: View {
    let store: BotStore
    private static let botId = "ada"

    public init(store: BotStore) {
        self.store = store
        let now = Date()
        let at = Calendar.current.date(byAdding: .hour, value: 2, to: now) ?? now
        let ended = now.addingTimeInterval(-3600)
        FollowUpDirectory.shared.seed(botId: Self.botId, followUps: [
            KithFollowUp(id: "f1", reason: "Check the Lisbon flights again", at: at,
                         source: .init(chat: Self.botId, entry: "p1"), quote: "I'll look at the Lisbon flights again later."),
            KithFollowUp(id: "f2", state: .fired, reason: "Check the dentist reply", at: ended, source: .init(chat: Self.botId, entry: "p2"),
                         quote: "I'll check for a reply from the dentist.", endedAt: ended, reply: .init(chat: Self.botId, entry: "r2")),
        ])
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            agent("p1", "Flights to Lisbon are all above your limit today. I'll look at the flights again later.")
            agent("p2", "The dentist hasn't answered yet. I'll check for a reply from the dentist.")
            reply
            Spacer(minLength: 0)
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.background)
        .environment(store)
    }

    private func entry(_ id: String, _ text: String, mark: EntryFollowUpMark? = nil) -> Entry {
        var data = EntryData(text: text)
        data.followUp = mark
        return Entry(id: id, seq: 1, botId: Self.botId, rev: 1, kind: "text", turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }

    private func agent(_ id: String, _ text: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(text).foregroundStyle(Palette.ink)
            FollowUpChips(entry: entry(id, text))
        }
    }

    private var reply: some View {
        let e = entry("r2", "Yes, the dentist wrote back: Thursday 10:30 is free.",
                      mark: EntryFollowUpMark(id: "f2", quote: "I'll check for a reply from the dentist."))
        return VStack(alignment: .leading, spacing: 6) {
            FollowUpReplyLine(entry: e)
            Text(e.data.text ?? "").foregroundStyle(Palette.ink)
        }
    }
}
