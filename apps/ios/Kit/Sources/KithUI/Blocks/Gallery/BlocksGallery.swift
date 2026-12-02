#if DEBUG
import KithKit
import SwiftUI
import UIKit

/// Every fixture of the blocks contract drawn in its place, with light or dark and default or AX3 type, for the
/// designer and for screenshots. Debug builds only: the whole file, the fixtures it reads
/// (`BlocksFixtures.gen.swift`) and its one hook (ComponentGallery's `blocks` section) are inside `#if DEBUG`.
public struct BlocksGallery: View {
    @State private var dark: Bool
    @State private var ax3: Bool

    public init(dark: Bool = false, ax3: Bool = false) {
        _dark = State(initialValue: dark)
        _ax3 = State(initialValue: ax3)
    }

    private let cases: [FixtureCase] = BlocksFixtures.all.compactMap(FixtureCase.init)

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 16) {
                Toggle("Dark", isOn: $dark)
                Toggle("AX3", isOn: $ax3)
            }
            .font(.footnote).padding(.horizontal, 16).padding(.vertical, 8)
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    tinted
                    ForEach(cases) { item in
                        VStack(alignment: .leading, spacing: 8) {
                            Text("\(item.path) · \(item.place.rawValue)").kithText(.code).foregroundStyle(Palette.muted)
                            VStack(alignment: .leading, spacing: BlockMetrics.blockSpacing) {
                                ForEach(item.blocks) { block in
                                    BlockView(block: block, place: item.place, context: context(for: item))
                                }
                            }
                        }
                        .padding(.horizontal, item.place == .ask ? 16 : 20)
                    }
                }
                .padding(.vertical, 16)
            }
        }
        .background(Palette.background)
        .preferredColorScheme(dark ? .dark : .light)
        .dynamicTypeSize(ax3 ? .accessibility3 : .large)
        .onAppear { KithUIFonts.register() }
    }

    /// The ask surface in a real agent colour (the fixtures carry none, so they draw neutral): gallery only.
    private var tinted: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("choice-ask.json with agent kith:coral · ask").kithText(.code).foregroundStyle(Palette.muted)
            ForEach(cases.filter { $0.path == "choice-ask.json" || $0.path == "form-ask.json" }) { item in
                ForEach(item.blocks) { block in
                    BlockView(block: Self.coral(block), place: .ask, context: context(for: item))
                }
            }
        }
        .padding(.horizontal, 16)
    }

    private static func coral(_ block: Blocks.Block) -> Blocks.Block {
        var copy = block
        copy.agent = "kith:coral"
        return copy
    }

    /// A fixed `now` and drawn pictures: a compat fixture gets none, so the missing-image state shows too.
    private func context(for item: FixtureCase) -> BlockContext {
        BlockContext(now: Date(timeIntervalSince1970: 1_764_662_400),
                     loadImage: { file in item.path.hasPrefix("compat/") || file.hasPrefix("thm_") ? nil : Self.picture(file) })
    }

    private static func picture(_ file: String) -> Image {
        let hue = Double(file.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) % 100 }) / 100
        let size = CGSize(width: 320, height: 320)
        let image = UIGraphicsImageRenderer(size: size).image { ctx in
            let colors = [UIColor(hue: hue, saturation: 0.35, brightness: 0.95, alpha: 1).cgColor,
                          UIColor(hue: hue + 0.1, saturation: 0.55, brightness: 0.75, alpha: 1).cgColor]
            let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors as CFArray, locations: [0, 1])!
            ctx.cgContext.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: size.width, y: size.height), options: [])
        }
        return Image(uiImage: image)
    }
}

/// One fixture file's body, read as the app reads a host's blocks.
struct FixtureCase: Identifiable {
    let path: String
    let place: Blocks.Place
    let blocks: [Blocks.Block]
    var id: String { path }

    private struct File: Decodable {
        let place: String
        let body: [Blocks.Block]
    }

    init?(_ entry: BlocksFixtures.Entry) {
        guard let file = try? JSONDecoder().decode(File.self, from: Data(entry.json.utf8)) else { return nil }
        path = entry.path
        place = Blocks.Place(rawValue: file.place) ?? .unknown
        blocks = file.body
    }
}

#Preview("Blocks gallery") { BlocksGallery() }
#Preview("Blocks gallery, dark AX3") { BlocksGallery(dark: true, ax3: true) }
#endif
