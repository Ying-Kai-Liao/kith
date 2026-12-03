import KithKit
import SwiftUI

/// Which ask the sheet opens at, and whose asks it holds: one chat's (`chat`), or every owned computer's.
struct AskSheetRequest: Identifiable, Equatable {
    let id = UUID()
    var chat: String?
    var entryId: String?
}

/// "Needs you": one tinted card per page with the next peeking at the right edge. The cards are the shipped ones
/// (Approval, Access, Key, Limit), answered through the same calls as in the chat. An answered card folds to one line,
/// the next slides in, and the sheet closes after the last. An ask that arrives meanwhile goes to the end.
struct AskSheet: View {
    let sources: [FeedAskSource]
    let request: AskSheetRequest

    /// Every ask the sheet has shown, in order, so a folded one keeps its place and its words.
    private struct Slot: Equatable {
        var card: FeedAskCard
        var outcome: String?
    }

    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var deck: [Slot] = []
    @State private var page: String?
    @State private var chosen: [String: String] = [:]
    @State private var detent: PresentationDetent = .medium

    private var live: [FeedAskCard] {
        let computers = sources.map { request.chat.map($0.computer(chat:)) ?? $0.computer }
        return AskQueue.cards(computers: computers)
    }

    /// The deck as drawn: what was shown, then what arrived since and is not kept yet.
    private var slots: [Slot] {
        let now = live
        var out = deck.map { slot in Slot(card: now.first { $0.id == slot.card.id } ?? slot.card, outcome: slot.outcome) }
        let known = Set(out.map(\.card.id))
        out += now.filter { !known.contains($0.id) }.map { Slot(card: $0, outcome: nil) }
        return out
    }

    private var waiting: Int { slots.filter { $0.outcome == nil }.count }

    var body: some View {
        let shown = slots
        VStack(spacing: 0) {
            header(shown)
            GeometryReader { proxy in
                // A page is most of the width, with the next one peeking; the last gets trailing room so it snaps to the
                // leading gutter like the rest.
                let gutter = KithSpacing.gutter
                let pageWidth = proxy.size.width * 0.86 - gutter
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 12) {
                        ForEach(shown, id: \.card.id) { slot in
                            pageView(slot).frame(width: pageWidth).id(slot.card.id)
                        }
                    }
                    .scrollTargetLayout()
                }
                .contentMargins(.leading, gutter, for: .scrollContent)
                .contentMargins(.trailing, max(proxy.size.width - gutter - pageWidth - 12, 0), for: .scrollContent)
                .scrollTargetBehavior(.viewAligned)
                .scrollPosition(id: $page)
                .scrollDismissesKeyboard(.interactively)
            }
        }
        .background(Palette.background)
        .presentationDetents([.medium, .large], selection: $detent)
        .presentationDragIndicator(.visible)
        .onAppear {
            if shown.isEmpty { dismiss(); return }
            deck = shown
            let start = request.entryId.flatMap { id in shown.first { $0.card.entry?.id == id } } ?? shown.first
            page = start?.card.id
            detent = isKey(start) ? .large : .medium
        }
        .onChange(of: live.map(\.id)) { fold() }
        .onChange(of: page) { detent = isKey(slots.first { $0.card.id == page }) ? .large : .medium }
    }

    private func isKey(_ slot: Slot?) -> Bool { slot?.card.entry?.data.card == "key" && slot?.outcome == nil }

    // MARK: header

    private func header(_ shown: [Slot]) -> some View {
        HStack(spacing: 10) {
            HStack(spacing: 6) {
                Text("Needs you").kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                CountBadge(waiting)
            }
            dots(shown)
            Spacer(minLength: 0)
            Button("Done") { dismiss() }
                .kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                .frame(minWidth: 44, minHeight: 44)
        }
        .padding(.horizontal, KithSpacing.gutter)
        .padding(.top, 14)
    }

    private func dots(_ shown: [Slot]) -> some View {
        HStack(spacing: 4) {
            ForEach(shown, id: \.card.id) { slot in
                let current = slot.card.id == page
                Capsule().fill(current ? Palette.ink : Palette.line).frame(width: current ? 14 : 5, height: 5)
            }
        }
        .accessibilityHidden(true)
    }

    // MARK: pages

    @ViewBuilder private func pageView(_ slot: Slot) -> some View {
        let card = slot.card
        let tint = AgentTint.resolve(card.color)
        VStack(alignment: .leading, spacing: 8) {
            if let outcome = slot.outcome {
                folded(outcome, tint: tint)
            } else {
                label(card)
                ScrollView(.vertical, showsIndicators: false) { cardView(card, tint: tint) }
            }
        }
        .padding(.vertical, 12)
    }

    /// The kind as a label and icon over the card, with who asked and where.
    private func label(_ card: FeedAskCard) -> some View {
        let kind = AskQueue.kind(card)
        let agent = sources.first { $0.id == card.computerId }?.bots()[card.chat]?.name ?? card.entry?.data.agent
        return HStack(spacing: 6) {
            Image(systemName: kind.symbol)
            Text(kind.label).fontWeight(.semibold)
            if let agent { Text("\u{00B7} \(agent)").foregroundStyle(Palette.muted) }
            Spacer(minLength: 0)
        }
        .kithText(.label).foregroundStyle(Palette.ink2)
        .padding(.horizontal, 4)
    }

    private func folded(_ outcome: String, tint: AgentTint) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.positive)
            Text(outcome).kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 44)
        .background(tint.a.opacity(0.14), in: Capsule())
    }

    /// The shipped card for the ask. Every answer goes through the source's own calls, so the paths are the chat's.
    @ViewBuilder private func cardView(_ card: FeedAskCard, tint: AgentTint) -> some View {
        if let entry = card.entry, let source = sources.first(where: { $0.id == card.computerId }) {
            let bot = source.bots()[card.chat]
            let agent = bot?.name ?? entry.data.agent ?? "The agent"
            let answering = source.answering(entry.id)
            if entry.data.isSecretCard, entry.data.card == "key" {
                KeyCard(entry: entry, agentName: agent, hostName: source.hostName, tint: tint, answering: answering,
                        save: { account, values in
                            try await source.provide(entry, account, values)
                            chosen[card.id] = "saved"
                        },
                        deny: { answer(card, source, entry, option: "deny") })
            } else if entry.data.isSecretCard {
                AccessCard(entry: entry, agentName: agent, tint: tint, answering: answering) { option in
                    answer(card, source, entry, option: option)
                }
            } else if RoomInviteLogic.isCard(entry) {
                RoomInviteCardView(entry: entry, room: bot?.name, answering: answering) { option in
                    answer(card, source, entry, option: option)
                }
            } else if entry.data.limit != nil {
                LimitCardView(entry: entry, tint: tint, answering: answering, board: true) { option in
                    answer(card, source, entry, option: option)
                }
            } else {
                PermissionCard(entry: entry, hostName: source.hostName, tint: tint, agent: bot, answering: answering,
                               respond: { option in answer(card, source, entry, option: option) })
            }
        }
    }

    private func answer(_ card: FeedAskCard, _ source: FeedAskSource, _ entry: Entry, option: String?) {
        // A second tap while the first is on its way does nothing (`BotStore.respond` guards it too).
        guard source.answering(entry.id) == nil else { return }
        chosen[card.id] = option
        source.respond(entry, option)
    }

    // MARK: folding

    /// An ask that left the list (answered here, closed elsewhere) folds to its outcome; the next one slides in.
    private func fold() {
        let ids = Set(live.map(\.id))
        var folded: [String] = []
        var next = slots
        for index in next.indices where next[index].outcome == nil && !ids.contains(next[index].card.id) {
            let card = next[index].card
            next[index].outcome = AskQueue.outcome(card, option: chosen[card.id])
            folded.append(card.id)
        }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { deck = next }
        // Only move on when the page in view folded (or nothing is left); an ask closed on another page leaves the reader be.
        guard !folded.isEmpty, page.map(folded.contains) ?? true || next.allSatisfy({ $0.outcome != nil }) else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(700))
            if let upcoming = deck.first(where: { $0.outcome == nil }) {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { page = upcoming.card.id }
            } else {
                try? await Task.sleep(for: .milliseconds(500))
                dismiss()
            }
        }
    }
}

/// The sheet over any view: opens on `request`, for the sources it is given.
struct AskSheetModifier: ViewModifier {
    @Binding var request: AskSheetRequest?
    let sources: [FeedAskSource]

    func body(content: Content) -> some View {
        content.sheet(item: $request) { request in
            AskSheet(sources: sources, request: request)
        }
    }
}

extension View {
    func askSheet(_ request: Binding<AskSheetRequest?>, sources: [FeedAskSource]) -> some View {
        modifier(AskSheetModifier(request: request, sources: sources))
    }
}
