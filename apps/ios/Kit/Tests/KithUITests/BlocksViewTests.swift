#if DEBUG
import SwiftUI
import Testing
@testable import KithKit
@testable import KithUI

// The block renderers (docs/design/DESIGN.md "Blocks"): every fixture of the contract draws in each place that
// allows its type, whatever a newer host sent, and the contract's value rules hold.

@MainActor @Suite struct BlocksViewTests {
    private struct Case { let path: String; let block: Blocks.Block }

    private static let cases: [Case] = BlocksFixtures.all.flatMap { entry in
        FixtureCase(entry).map { item in item.blocks.map { Case(path: entry.path, block: $0) } } ?? []
    }

    private func allowed(_ block: Blocks.Block) -> [Blocks.Place] {
        let places: [Blocks.Place] = [.glance, .page, .ask, .feed]
        // A type this version doesn't know has no place that lists it: it draws its fallback in all of them.
        if case .unknown = block.body { return places }
        return places.filter { Blocks.places[$0]?.types.contains(block.body.typeName) == true }
    }

    @Test func everyFixtureDrawsInEachAllowedPlace() {
        #expect(!Self.cases.isEmpty)
        for item in Self.cases {
            let places = allowed(item.block)
            #expect(!places.isEmpty, "\(item.path): no place allows \(item.block.body.typeName)")
            for place in places {
                for size in [DynamicTypeSize.large, .accessibility3] {
                    let view = BlockView(block: item.block, place: place, context: BlockContext(now: Date(timeIntervalSince1970: 1_764_662_400)))
                        .frame(width: 350)
                        .dynamicTypeSize(size)
                    let renderer = ImageRenderer(content: view)
                    #expect(renderer.uiImage != nil, "\(item.path) in \(place) at \(size)")
                }
            }
        }
    }

    @Test func aBlockWithAnUnknownTypeOrABrokenBodyDrawsItsFallback() {
        let unknown = Self.cases.filter { if case .unknown = $0.block.body { true } else { false } }
        #expect(!unknown.isEmpty)
        for item in unknown {
            let image = ImageRenderer(content: BlockView(block: item.block, place: .page).frame(width: 350)).uiImage
            #expect(image != nil, "\(item.path)")
        }
    }

    @Test func extremeWholeNumbersDrawWithoutOverflow() {
        let extremes: [Int64] = [Int64.max, Int64.min, 0]
        let chart = { (kind: Blocks.ChartKind) in
            Blocks.Block(id: "c", fallback: "x", body: .chart(.init(kind: kind, series: [.init(points: extremes.enumerated().map { .init(x: "p\($0.offset)", y: $0.element) }),
                                                                                         .init(points: extremes.reversed().enumerated().map { .init(x: "p\($0.offset)", y: $0.element) })], alt: "extremes")))
        }
        let metric = Blocks.Block(id: "m", fallback: "x", body: .metric(.init(items: [.init(label: "A", value: "1", spark: extremes)])))
        for block in [chart(.bars), chart(.line), metric] {
            for size in [DynamicTypeSize.large, .accessibility3] {
                #expect(ImageRenderer(content: BlockView(block: block, place: .page).frame(width: 350).dynamicTypeSize(size)).uiImage != nil)
            }
        }
        #expect(BlockFormat.number(Int64.min, decimals: 2, prefix: nil, suffix: nil).hasPrefix("-"))
    }

    @Test func everyIconButUnknownHasASymbol() {
        for icon in [Blocks.Icon.doc, .topic, .check, .alert, .calendar, .clock, .person, .people, .place, .flight, .train, .car,
                     .cart, .money, .chart, .code, .bug, .package, .mail, .phone, .photo, .video, .link, .flag] {
            #expect(BlockIcon.symbol(icon) != nil, "\(icon)")
        }
        #expect(BlockIcon.symbol(.unknown) == nil)
    }

    @Test func chartNumbersFollowTheContractsFormat() {
        #expect(BlockFormat.number(188, decimals: nil, prefix: "$", suffix: nil) == "$188")
        #expect(BlockFormat.number(1250, decimals: 2, prefix: "$", suffix: nil) == "$12.50")
        #expect(BlockFormat.number(5, decimals: 2, prefix: nil, suffix: "%") == "0.05%")
        #expect(BlockFormat.number(-1250, decimals: 1, prefix: "$", suffix: nil) == "$-125.0")
        #expect(BlockFormat.number(0, decimals: 0, prefix: nil, suffix: nil) == "0")
    }

    @Test func progressAndDurationRead() {
        #expect(BlockFormat.progress(.init(label: "Retire Python", done: 14, total: 16, unit: "merged")) == "14 of 16 merged")
        #expect(BlockFormat.progress(.init(label: "A", done: 1, total: 2)) == "1 of 2")
        #expect(BlockFormat.duration(17) == "0:17")
        #expect(BlockFormat.duration(723) == "12:03")
        #expect(BlockFormat.duration(3723) == "1:02:03")
    }

    @Test func longTextFoldsAtTheContractsLimitAndShortTextDoesNot() {
        #expect(BlockFormat.fold("short", at: Blocks.Limits.textBlockMdFoldAt) == nil)
        let long = (1 ... 20).map { "Line \($0) " + String(repeating: "x", count: 40) }.joined(separator: "\n")
        let folded = BlockFormat.fold(long, at: Blocks.Limits.textBlockMdFoldAt)
        #expect(folded != nil)
        #expect((folded?.shown.count ?? 0) <= Blocks.Limits.textBlockMdFoldAt)
        #expect((folded?.hidden ?? 0) > 0)
    }

    @Test func aChoiceLapsesOnlyPastItsUntil() {
        let now = Date(timeIntervalSince1970: 1000)
        #expect(!BlockFormat.lapsed(until: nil, now: now))
        #expect(!BlockFormat.lapsed(until: 1_000_001, now: now))
        #expect(BlockFormat.lapsed(until: 999_999, now: now))
    }

    @Test func formValuesConvertAsTheFieldDocSays() {
        #expect(FormValue.text(date: FormValue.date("2026-12-05")!) == "2026-12-05")
        #expect(FormValue.text(time: FormValue.time("09:30")!) == "09:30")
        #expect(FormValue.date("5 Dec") == nil)
        #expect(FormValue.toggle("true") && !FormValue.toggle("false") && !FormValue.toggle(nil))
        #expect(FormValue.text(toggle: true) == "true" && FormValue.text(toggle: false) == "false")
        #expect(FormValue.number("12a.5.6") == "12.56")
        #expect(FormValue.number("-3,5") == "-3.5")
    }

    /// Gallery pictures for the PR: set TEST_RUNNER_BLOCKS_SHOTS_DIR to a folder and the fixtures are rendered there as
    /// PNGs (light, dark, AX3). Without it the test draws nothing and passes.
    @Test func galleryShots() throws {
        guard let dir = ProcessInfo.processInfo.environment["BLOCKS_SHOTS_DIR"] else { return }
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let items = BlocksFixtures.all.compactMap(FixtureCase.init)
        // The ask surface in a real agent colour, for the designer (the fixtures carry none).
        for scheme in [ColorScheme.light, .dark] {
            let asks = items.filter { $0.path == "choice-ask.json" || $0.path == "form-ask.json" }.flatMap(\.blocks)
            let view = VStack(alignment: .leading, spacing: 16) {
                ForEach(asks) { block in
                    BlockView(block: { var b = block; b.agent = "kith:coral"; return b }(), place: .ask,
                              context: BlockContext(now: Date(timeIntervalSince1970: 1_764_662_400)))
                }
            }
            .padding(20).frame(width: 390, alignment: .leading).background(Palette.background).environment(\.colorScheme, scheme)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 2
            if let png = renderer.uiImage?.pngData() {
                try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("blocks-ask-coral-\(scheme == .dark ? "dark" : "light").png"))
            }
        }
        for (name, scheme, size) in [("light", ColorScheme.light, DynamicTypeSize.large), ("dark", .dark, .large), ("ax3", .light, .accessibility3)] {
            // A tall render fails to encode, so each picture holds a few fixtures.
            let chunks = stride(from: 0, to: items.count, by: 6).map { Array(items[$0 ..< min($0 + 6, items.count)]) }
            for (index, group) in chunks.enumerated() {
                let page = String(index)
                let view = VStack(alignment: .leading, spacing: 20) {
                    ForEach(Array(group)) { item in
                        VStack(alignment: .leading, spacing: 6) {
                            Text("\(item.path) · \(item.place.rawValue)").font(.caption.monospaced()).foregroundStyle(Palette.muted)
                            ForEach(item.blocks) { block in
                                BlockView(block: block, place: item.place,
                                          context: BlockContext(now: Date(timeIntervalSince1970: 1_764_662_400),
                                                                loadImage: { _ in Image(systemName: "mountain.2.fill") }))
                            }
                        }
                    }
                }
                .padding(20).frame(width: 390, alignment: .leading)
                .background(Palette.background)
                .environment(\.colorScheme, scheme).dynamicTypeSize(size)
                let renderer = ImageRenderer(content: view)
                renderer.scale = 2
                guard let png = renderer.uiImage?.pngData() else { Issue.record("no image for \(name)-\(page)"); continue }
                try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("blocks-\(name)-\(page).png"))
            }
        }
    }
}
#endif
