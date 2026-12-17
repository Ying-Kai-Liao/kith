import KithKit
import SwiftUI

/// What a block needs from the screen that holds it, and how it tells that screen what the person did. P1 has no
/// host calls: every interaction is a callback. Nothing here reads the clock (`now` comes in) or the network
/// (`loadImage` is given a host file id and answers a picture or nil).
public struct BlockContext {
    public var now: Date
    public var loadImage: (String) -> Image?
    public var onOpen: (Blocks.Target) -> Void
    public var onPick: ([String]) -> Void
    public var onSubmit: ([String: String]) -> Void
    /// "Not now" on a form.
    public var onDismiss: () -> Void
    /// The stored colour (`kith:coral`) an agent's ask is tinted with. A block's `agent` is the agent's id; a screen that
    /// knows the agent's chat answers its colour. The default reads `agent` as the colour itself (the gallery's fixtures).
    public var agentColor: (String?) -> String?

    public init(now: Date = .distantPast, loadImage: @escaping (String) -> Image? = { _ in nil },
                onOpen: @escaping (Blocks.Target) -> Void = { _ in }, onPick: @escaping ([String]) -> Void = { _ in },
                onSubmit: @escaping ([String: String]) -> Void = { _ in }, onDismiss: @escaping () -> Void = {},
                agentColor: @escaping (String?) -> String? = { $0 }) {
        self.agentColor = agentColor
        self.now = now
        self.loadImage = loadImage
        self.onOpen = onOpen
        self.onPick = onPick
        self.onSubmit = onSubmit
        self.onDismiss = onDismiss
    }
}

/// One block, drawn natively from its data (docs/design/DESIGN.md "Blocks"). A type this version can't draw, or a
/// body it can't read, draws the block's `fallback` as body text with no warning. A block sent again with the same
/// `id` crossfades in place.
public struct BlockView: View {
    let block: Blocks.Block
    let place: Blocks.Place
    let context: BlockContext

    public init(block: Blocks.Block, place: Blocks.Place, context: BlockContext = BlockContext()) {
        self.block = block
        self.place = place
        self.context = context
    }

    public var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentTransition(.opacity)
            .animation(Motion.fade, value: block)
    }

    @ViewBuilder private var content: some View {
        switch block.body {
        case let .text(text): TextBlockView(text: text)
        case let .rows(rows): RowsBlockView(rows: rows, place: place, context: context)
        case let .facts(facts): FactsGroupView(items: facts.items)
        case let .metric(metric): MetricBlockView(metric: metric)
        case let .chart(chart): ChartBlockView(chart: chart)
        case let .image(image): ImageBlockView(image: image, context: context)
        case let .choice(choice): ChoiceBlockView(block: block, choice: choice, context: context)
        case let .form(form): FormBlockView(block: block, form: form, context: context)
        case let .progress(progress): ProgressBlockView(progress: progress)
        case let .link(link): LinkBlockView(link: link, context: context)
        // The Feed's own types are drawn properly in the Feed card; anywhere else their twin says what they hold.
        case .weather, .checklist, .message, .unknown: FallbackText(text: block.fallback)
        }
    }
}

/// The block's `fallback` as body text: an unknown type, a broken one, or an enum value this version can't draw.
struct FallbackText: View {
    let text: String

    var body: some View {
        Text(text).kithText(.body).foregroundStyle(Palette.ink).frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A word in the tone's colour. `waiting` is the 7 pt ink dot before it; neutral keeps the caller's colour.
struct ToneText: View {
    let text: String
    let tone: Blocks.Tone?
    let neutral: Color

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            if tone == .waiting {
                Circle().fill(Palette.ink).frame(width: BlockMetrics.waitingDot, height: BlockMetrics.waitingDot)
                    .accessibilityHidden(true)
            }
            Text(text).foregroundStyle(color)
        }
    }

    private var color: Color {
        switch tone {
        case .good: Palette.positive
        case .bad: Palette.negative
        default: neutral
        }
    }
}

/// The folded line a choice or form becomes once answered or lapsed: an optional check, text with one bold part,
/// and a time.
struct BlockPill: View {
    let check: Bool
    let lead: String
    let bold: String?
    let time: String

    var body: some View {
        HStack(spacing: 6) {
            if check {
                DoneMark().font(.footnote).accessibilityHidden(true)
            }
            (Text(lead) + Text(bold.map { " " + $0 } ?? "").fontWeight(.semibold).foregroundStyle(Palette.ink)
                + Text(time.isEmpty ? "" : " · " + time))
                .font(.footnote).foregroundStyle(Palette.muted)
        }
        .padding(.vertical, BlockMetrics.pillPaddingV).padding(.horizontal, BlockMetrics.pillPaddingH)
        .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.rowTool + 8, style: .continuous))
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(lead + (bold.map { " " + $0 } ?? "") + (time.isEmpty ? "" : ", " + time)))
    }
}

/// The agent's face at a small size, from its id; nothing when the block names no agent.
struct AgentFace: View {
    let agent: String?
    var size: CGFloat
    /// The agent's stored colour, when the screen knows it; else the face takes the one its id gives.
    var color: String = ""

    var body: some View {
        if let agent, !agent.isEmpty {
            BotAvatar(portrait: CrewAvatar.asset(source: nil, id: agent, name: agent, isGroup: false), color: color, id: agent, size: size, showsBadge: false)
        }
    }
}

/// The icons a lead may be, as SF Symbols (the contract's Icon doc). `.unknown` has none: the lead draws nothing.
enum BlockIcon {
    static func symbol(_ icon: Blocks.Icon) -> String? {
        switch icon {
        case .doc: "doc.text"
        case .topic: "text.bubble"
        case .check: "checkmark.circle"
        case .alert: "exclamationmark.triangle"
        case .calendar: "calendar"
        case .clock: "clock"
        case .person: "person"
        case .people: "person.2"
        case .place: "mappin.and.ellipse"
        case .flight: "airplane"
        case .train: "tram"
        case .car: "car"
        case .cart: "cart"
        case .money: "banknote"
        case .chart: "chart.bar"
        case .code: "chevron.left.forwardslash.chevron.right"
        case .bug: "ant"
        case .package: "shippingbox"
        case .mail: "envelope"
        case .phone: "phone"
        case .photo: "photo"
        case .video: "play.rectangle"
        case .link: "link"
        case .flag: "flag"
        case .open: "circle.dashed"
        case .unknown: nil
        }
    }
}
