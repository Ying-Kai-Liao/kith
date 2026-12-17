import KithKit
import SwiftUI

/// The chips under the message that made a promise, one per follow-up tied to it (design: Routines v5, step 4).
/// A tap while coming opens a menu with Cancel follow-up; a tap once done goes to the reply.
struct FollowUpChips: View {
    let entry: Entry
    @Environment(BotStore.self) private var model
    private let directory = FollowUpDirectory.shared

    var body: some View {
        let chips = directory.lookup(entry.botId).chips(for: entry.id)
        Group {
            if !chips.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(chips) { FollowUpChip(followUp: $0, botId: entry.botId) }
                }
            }
        }
        .task(id: entry.id) { directory.ensure(botId: entry.botId, model: model) }
    }
}

struct FollowUpChip: View {
    let followUp: KithFollowUp
    let botId: String
    @Environment(BotStore.self) private var model

    var body: some View {
        let text = FollowUpLookup.chipText(followUp)
        switch FollowUpLookup.tap(followUp) {
        case .menu:
            Menu {
                Button("Cancel follow-up", systemImage: "xmark", role: .destructive) {
                    FollowUpDirectory.shared.cancel(followUp, botId: botId, model: model)
                }
            } label: { capsule(text) }
            .accessibilityLabel("Follow-up \(text)")
        case .reply:
            Button {
                if let reply = followUp.reply { model.focusEntry = BotStore.FocusEntry(chat: reply.chat, entry: reply.entry) }
            } label: { capsule(text) }
            .buttonStyle(.plain)
            .accessibilityLabel("Follow-up \(text)")
            .accessibilityHint("Goes to the reply")
        case nil:
            capsule(text).accessibilityLabel("Follow-up \(text)")
        }
    }

    private func capsule(_ text: String) -> some View {
        let ended = followUp.state != .coming
        return HStack(spacing: 4) {
            Image(systemName: "clock").font(.system(size: 13))
            Text("Follow-up").font(.system(size: 13, weight: .semibold))
            Text(text).font(.system(size: 13).monospacedDigit()).strikethrough(followUp.state == .cancelled)
        }
        .foregroundStyle(ended ? Palette.ink2 : Palette.ink)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .overlay(Capsule().strokeBorder(Palette.line, lineWidth: 1))
        .contentShape(Capsule())
    }
}

/// The line a fired reply opens with: a clock, "Follow-up" and the promise quoted. A tap goes to the promise.
struct FollowUpReplyLine: View {
    let entry: Entry
    @Environment(BotStore.self) private var model
    private let directory = FollowUpDirectory.shared

    var body: some View {
        let found = directory.lookup(entry.botId).answered(by: entry)
        Group {
            if let mark = entry.data.followUp {
                line(text: found.map { FollowUpLookup.lineText($0, mark: mark) } ?? mark.quote ?? "", from: found?.source)
            } else if let found {
                line(text: FollowUpLookup.lineText(found, mark: nil), from: found.source)
            }
        }
        // A reply that arrived before the answer knew it ended: read once more.
        .task(id: entry.id) { directory.ensure(botId: entry.botId, model: model, force: entry.data.followUp != nil && found == nil) }
    }

    @ViewBuilder private func line(text: String, from source: KithFollowUp.Source?) -> some View {
        if !text.isEmpty {
            Button {
                if let source, let id = source.entry { model.focusEntry = BotStore.FocusEntry(chat: source.chat, entry: id) }
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "clock").font(.system(size: 13))
                    Text("Follow-up").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.ink2)
                    Text("\u{201C}\(text)\u{201D}").font(.system(size: 13)).foregroundStyle(Palette.muted).lineLimit(1)
                }
            }
            .buttonStyle(.plain)
            .disabled(source?.entry == nil)
            .accessibilityLabel("Follow-up: \(text)")
        }
    }
}
