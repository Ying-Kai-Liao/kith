import KithKit
import SwiftUI

/// An approval or a question from the agent, as the redesign's decision card: what it wants, where it runs, and the
/// answers as buttons in the agent's colour pair. Answering calls `respond` exactly as before; the card disables
/// every button while an answer is on its way, so a double tap sends once.
struct PermissionCard: View {
    let entry: Entry
    let hostName: String
    /// The agent's colour pair (neutral grey for an old colour).
    var tint: AgentTint = .neutral
    /// The agent that "says" the intent: its name and avatar (the chat's bot). Nil falls back to `data.agent`.
    var agent: Bot?
    /// The option whose answer is on its way to the computer, if any.
    var answering: String?
    /// Set when the owner has to answer (a guest's chat): "Waiting for <name>" in place of the buttons.
    var waiting: String?
    let respond: (String?) -> Void
    /// Answered, with an old run still holding the session: the row under the outcome (nil when not held).
    var held: HeldRunModel?
    var stop: () -> Void = {}
    /// The divider after the owner stopped the old run from this card.
    var stopped: StoppedRun?
    @State private var expanded = false
    @State private var confirming = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var d: EntryData { entry.data }
    private var pending: Bool { d.status == "pending" }

    private var headline: String {
        switch d.toolKind {
        case "execute": "Wants to run a command"
        case "edit", "delete", "move": "Wants to change files"
        case "fetch": "Wants to access the web"
        case "read", "search": "Wants to read files"
        default: "Wants to use a tool"
        }
    }

    private var place: String {
        "Runs on \(hostName)\(d.cwd.map { " · \(($0 as NSString).lastPathComponent)" } ?? "")\(d.chain.map { " · \($0)" } ?? "")"
    }

    /// The facts to draw, or nil for today's card (an older host sends none).
    private var facts: [CardFact]? { d.shownFacts }

    /// The card's values; the option ids are the host's. "Runs on <Mac>" stays above unless a fact already says where
    /// it runs (its `place`); then only who asked (`chain`) stays.
    var cardModel: DecisionCardModel {
        // A question to the person: the question is the heading and its own answers the buttons, no tool wording.
        if FeedAskCards.isQuestion(entry) {
            return DecisionCardModel(heading: place, question: d.title ?? "", options: (d.options ?? []).enumerated().map { i, o in
                DecisionOption(id: o.optionId, title: o.name, role: i == 0 ? .primary : .normal)
            })
        }
        // An escape card (an invitee's run asking past its folders): the ask's own title as the heading and its reason as
        // a sentence by the agent's name. An older host sends no barTitle: today's card.
        if GuestPrompt.isEscape(d.options ?? []), let bar = d.barTitle, !bar.isEmpty {
            var model = DecisionCardModel(heading: place, question: bar, detail: d.title.map {
                GuestPrompt.escapeReason(title: $0, agentId: d.agent, agentName: agent?.name)
            }, options: GuestPrompt.titled(ordered, edge: d.edge).map { o, title in
                DecisionOption(id: o.optionId, title: title, role: o.kind == "allow_once" ? .primary : o.kind.hasPrefix("allow") ? .normal : .destructive)
            })
            model.detailIsProse = true
            return model
        }
        let named = facts?.contains { $0.place == true } ?? false
        var model = DecisionCardModel(heading: named ? d.chain : place, question: headline, detail: d.title, options: GuestPrompt.titled(ordered, edge: d.edge).map { o, title in
            DecisionOption(id: o.optionId, title: title, role: o.kind == "allow_once" ? .primary : o.kind.hasPrefix("allow") ? .normal : .destructive)
        })
        model.pairedRows = macOrder
        return model
    }

    /// The intent-first card lays out its buttons as the Mac does: Allow | Deny, then This session | Always allow.
    private var macOrder: Bool { facts != nil && d.edge == nil }

    /// The slim line for a card this person can't answer: the host's `waitingLine`, when that is what `waiting` says.
    var slimLine: String? {
        guard pending, d.canAnswer == false, let line = d.waitingLine, !line.isEmpty, waiting == line else { return nil }
        return line
    }

    var body: some View {
        if let slimLine {
            WaitingCapsule(line: slimLine)
        } else {
            card
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 8) {
            if pending, waiting == nil, let facts {
                // The host read the call: what the agent says, what Kith sees, the check, Details, then the buttons.
                DecisionCard(cardModel, tint: tint, answering: answering) { respond($0) }
                    .intro(PermissionIntro(agent: agent?.name ?? d.agent ?? "The agent", avatar: agent, intent: d.intent,
                                           facts: facts, check: d.check, hostName: hostName, tint: tint))
                    .details(details)
            } else if pending, waiting == nil {
                DecisionCard(cardModel, tint: tint, answering: answering) { respond($0) }
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    Text(place).kithText(.label).foregroundStyle(Palette.muted)
                    Text(headline).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    if let title = d.title, !title.isEmpty {
                        Text(title).kithText(.code).foregroundStyle(Palette.muted).lineLimit(expanded ? nil : 3)
                    }
                    Text(waiting ?? outcome + (held == nil ? "" : " · waiting to go on"))
                        .kithText(.secondary).fontWeight(.medium).foregroundStyle(Palette.muted)
                    if let held {
                        HeldRunRow(model: held, onStop: { confirming = true })
                            .transition(.opacity)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
                .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
            }
            if let stopped {
                StoppedRunDivider(text: HeldRunModel.stoppedDivider(kind: stopped.kind, at: stopped.at), symbol: HeldRunModel.symbol(stopped.kind))
            }
            // With facts and a live card, Details sits inside the card, above the buttons.
            if hasDetail, !(pending && waiting == nil && facts != nil) {
                details.padding(.horizontal, 4)
            }
        }
        // The intent-first card takes the full width so its quote and button pairs fit (361 pt on an iPhone).
        .padding(.trailing, pending && waiting == nil && facts != nil ? 0 : 40)
        // A call the host could not read in full opens Details.
        .onAppear { if d.detailsOpen == true { expanded = true } }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: held)
        .kithDialog(held?.confirmTitle ?? "", isPresented: $confirming, message: held?.confirmMessage(agent: d.agent ?? "the agent")) {
            [DialogAction("Stop", destructive: true) { stop() }]
        }
        // The old run ended by itself (or another device stopped it): the open confirm has nothing left to ask.
        .onChange(of: held == nil) { _, gone in if gone { confirming = false } }
    }

    /// The Details disclosure: the raw command, detail text and diffs, as the host sent them.
    @ViewBuilder private var details: some View {
        if hasDetail {
            Disclosure(isExpanded: $expanded) {
                VStack(alignment: .leading, spacing: 8) {
                    if let command = d.command, !command.isEmpty {
                        CodeBox(text: command)
                    }
                    if let detail = d.detail, !detail.isEmpty {
                        CodeBox(text: String(detail.prefix(2000)))
                    }
                    ForEach(d.diffs ?? [], id: \.self) { DiffView(diff: $0) }
                }
                .padding(.top, 6)
            } label: {
                Text("Details").kithText(.secondary).fontWeight(.medium).foregroundStyle(Palette.muted)
            }
        }
    }

    /// Never for a card this person can't answer: the detail is the owner's to see.
    var hasDetail: Bool {
        d.canAnswer != false && (!(d.command ?? "").isEmpty || !(d.detail ?? "").isEmpty || !(d.diffs ?? []).isEmpty)
    }

    /// Ordered like Grok Bot: Allow once, Always allow, then Deny. The intent-first card goes in the Mac's order.
    private var ordered: [PermissionOption] {
        let rank = macOrder ? ["allow_once": 0, "reject_once": 1, "allow_session": 2, "allow_always": 3, "reject_always": 4]
                            : ["allow_once": 0, "allow_always": 1, "reject_once": 2, "reject_always": 3]
        return (d.options ?? []).sorted { (rank[$0.kind] ?? 9) < (rank[$1.kind] ?? 9) }
    }

    private var outcome: String {
        switch d.status {
        case "answered":
            // An "always" kith-auth couldn't keep stayed a once grant; the host says so in its own words.
            if let said = d.outcome, !said.isEmpty { return said }
            let chosen = d.options?.first { $0.optionId == d.selected }
            return switch chosen?.kind {
            case "allow_once": chosen?.optionId == GuestPrompt.taskOption ? "Allowed for this task" : "Allowed once"
            case "allow_always": "Always allowed"
            case "reject_once": "Denied"
            case "reject_always": "Never allowed"
            default: chosen?.name ?? "Answered"
            }
        case "cancelled": return "Cancelled"
        default: return "Expired — the agent moved on"
        }
    }
}

/// What the asker sees while the owner hasn't answered: "Waiting on Kai · Music folder", a dashed capsule with the owner's
/// face, the part after the dot in semibold (the design board's `.waitl`).
struct WaitingCapsule: View {
    let line: String

    private var parts: (owner: String, rest: String?) {
        let text = line.hasPrefix("Waiting on ") ? String(line.dropFirst("Waiting on ".count)) : line
        guard let dot = text.range(of: " \u{00B7} ") else { return (text, nil) }
        return (String(text[..<dot.lowerBound]), String(text[dot.upperBound...]))
    }

    var body: some View {
        HStack(spacing: 6) {
            PersonFace(name: parts.owner, id: "owner", size: 16)
            if let rest = parts.rest {
                Text("Waiting on \(parts.owner) \u{00B7} ").font(.system(size: 13)).foregroundStyle(Palette.muted)
                    + Text(rest).font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.ink)
            } else {
                Text(line).font(.system(size: 13)).foregroundStyle(Palette.muted)
            }
        }
        .padding(.vertical, 5)
        .padding(.horizontal, 10)
        .overlay(Capsule().strokeBorder(Palette.faint, style: StrokeStyle(lineWidth: 1, dash: [3, 3])))
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(line)
    }
}

struct CodeBox: View {
    let text: String

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(text)
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
                .padding(8)
        }
        .frame(maxHeight: 240)
        .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: 8))
    }
}

struct DiffView: View {
    let diff: FileDiff

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Image(systemName: diff.isNew ? "doc.badge.plus" : "doc.text")
                Text((diff.path as NSString).lastPathComponent).lineLimit(1)
                Spacer()
                Text("+\(diff.added)").foregroundStyle(Palette.added)
                Text("−\(diff.removed)").foregroundStyle(Palette.removed)
            }
            .font(.caption.monospaced())
            .foregroundStyle(Palette.secondary)
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(diff.patch.split(separator: "\n", omittingEmptySubsequences: false).prefix(80).enumerated()), id: \.offset) { _, line in
                        Text(line.isEmpty ? " " : String(line))
                            .foregroundStyle(line.hasPrefix("+") ? Palette.added : line.hasPrefix("-") ? Palette.removed : Palette.secondary)
                    }
                }
                .font(.system(.caption2, design: .monospaced))
                .padding(8)
            }
            .frame(maxHeight: 260)
            .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: 8))
        }
    }
}
