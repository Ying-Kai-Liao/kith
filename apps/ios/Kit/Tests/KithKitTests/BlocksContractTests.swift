import CryptoKit
import Foundation
import Testing
@testable import KithKit

// The blocks contract (serve/contract/blocks/contract.json) as KithKit reads it: the generated file is the contract's,
// and every fixture decodes without throwing: a known block to its variant, a newer host's to what the contract says
// (A6, W3, W4).

private let contractDir = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent() // BlocksContractTests.swift
    .deletingLastPathComponent() // KithKitTests
    .deletingLastPathComponent() // Tests
    .deletingLastPathComponent() // Kit
    .deletingLastPathComponent() // ios
    .deletingLastPathComponent() // apps
    .appending(path: "serve/contract/blocks")

private struct Fixture { var name: String; var raw: [[String: Any]]; var data: [Data] }

private func fixtures(_ sub: String) throws -> [Fixture] {
    let dir = contractDir.appending(path: "fixtures/\(sub)")
    return try FileManager.default.contentsOfDirectory(atPath: dir.path).filter { $0.hasSuffix(".json") }.sorted().map { name in
        let file = try JSONSerialization.jsonObject(with: Data(contentsOf: dir.appending(path: name))) as? [String: Any]
        let raw = file?["body"] as? [[String: Any]] ?? []
        return Fixture(name: sub + name, raw: raw, data: try raw.map { try JSONSerialization.data(withJSONObject: $0) })
    }
}

private func blocks(_ sub: String, _ name: String) throws -> [Blocks.Block] {
    let f = try #require(try fixtures(sub).first { $0.name == "\(sub)\(name).json" })
    return try f.data.map { try JSONDecoder().decode(Blocks.Block.self, from: $0) }
}

private func isUnknown(_ b: Blocks.Block) -> Bool {
    if case .unknown = b.body { return true }
    return false
}

@Test func blocksContractGenIsMadeFromContractJSONAsItIsNow() throws {
    // Else: node serve/contract/gen.mjs
    let hash = SHA256.hash(data: try Data(contentsOf: contractDir.appending(path: "contract.json")))
    #expect(hash.map { String(format: "%02x", $0) }.joined() == Blocks.sha256)
}

@Test func todaysBlocksReadAsTheVariantTheyNameAndWriteBackAsTheyCame() throws {
    let all = try fixtures("")
    #expect(!all.isEmpty)
    for f in all {
        for (data, raw) in zip(f.data, f.raw) {
            let block = try JSONDecoder().decode(Blocks.Block.self, from: data)
            #expect(!isUnknown(block), "\(f.name)")
            #expect(block.body.typeName == raw["type"] as? String, "\(f.name)")
            let back = try JSONSerialization.jsonObject(with: JSONEncoder().encode(block)) as? NSDictionary
            #expect(back?.isEqual(to: raw) == true, "\(f.name): written back differently")
        }
    }
}

@Test func anOlderHostsMinimalBlocksRead() throws {
    let all = try fixtures("compat/")
    #expect(!all.isEmpty)
    for f in all {
        for (data, raw) in zip(f.data, f.raw) {
            let block = try JSONDecoder().decode(Blocks.Block.self, from: data)
            #expect(!isUnknown(block), "\(f.name)")
            #expect(block.body.typeName == raw["type"] as? String, "\(f.name)")
            #expect(block.fallback == raw["fallback"] as? String, "\(f.name)")
            #expect(block.updated == nil && block.answered == nil, "\(f.name): left out reads as nil")
        }
    }
}

@Test func aNewerHostsBlocksNeverFailToDecode() throws {
    let all = try fixtures("unknown/")
    #expect(!all.isEmpty)
    for f in all {
        for (data, raw) in zip(f.data, f.raw) {
            do {
                let block = try JSONDecoder().decode(Blocks.Block.self, from: data)
                #expect(block.fallback == raw["fallback"] as? String, "\(f.name): a block keeps its fallback")
            } catch {
                Issue.record("\(f.name): \(error)")
            }
        }
    }
}

@Test func aTypeItDoesntKnowABodyThatDoesntReadAndAChartOrFieldKindItCantDrawDrawTheFallback() throws {
    for name in ["type-new", "chart-kind-new", "field-kind-new", "variant-broken"] {
        let first = try #require(try blocks("unknown/", name).first)
        #expect(isUnknown(first), "\(name)")
        #expect(!first.fallback.isEmpty, "\(name)")
    }
    // The sent type is kept, for a caller that wants to say what it didn't know.
    guard case let .unknown(type, raw) = try #require(try blocks("unknown/", "type-new").first).body else { Issue.record("type-new is unknown"); return }
    #expect(type == "table")
    // ...and so is the block, so a cached unknown block is written back unchanged.
    let first = try #require(try blocks("unknown/", "type-new").first)
    let written = try JSONSerialization.jsonObject(with: JSONEncoder().encode(first)) as? NSDictionary
    let sent = try #require(try fixtures("unknown/").first { $0.name == "unknown/type-new.json" }?.raw.first)
    #expect(written?.isEqual(to: sent) == true)
    _ = raw
}

@Test func anyOtherWordItDoesntKnowReadsAsTheContractSaysAndTheBlockStaysWhatItIs() throws {
    guard case let .facts(facts) = try #require(try blocks("unknown/", "tone-new").first).body else { Issue.record("tone-new is facts"); return }
    #expect(facts.items[0].tone == .neutral)
    guard case let .rows(lead) = try #require(try blocks("unknown/", "lead-kind-new").first).body else { Issue.record("lead-kind-new is rows"); return }
    #expect(lead.items[0].lead?.kind == .noLead)
    guard case let .rows(icon) = try #require(try blocks("unknown/", "icon-new").first).body else { Issue.record("icon-new is rows"); return }
    #expect(icon.items[0].lead?.icon == .unknown)
    guard case let .image(image) = try #require(try blocks("unknown/", "ratio-new").first).body else { Issue.record("ratio-new is an image"); return }
    #expect(image.ratio == .wide)
    guard case let .link(link) = try #require(try blocks("unknown/", "link-to-new").first).body else { Issue.record("link-to-new is a link"); return }
    #expect(link.to == .unknown)
    guard case let .rows(rows) = try #require(try blocks("unknown/", "field-new").first).body else { Issue.record("field-new is rows"); return }
    #expect(rows.items.count == 1, "fields this version doesn't know are ignored")
}

@Test func oneBadBlockInAListSpoilsNothingElse() throws {
    let list = try blocks("unknown/", "variant-broken")
    #expect(list.count == 2)
    #expect(isUnknown(list[0]))
    guard case .text = list[1].body else { Issue.record("the second block is text"); return }
    // Not even an object: still a block, with nothing to draw.
    let odd = try JSONDecoder().decode([Blocks.Block].self, from: Data(#"[null, "x", 3, {}]"#.utf8))
    #expect(odd.count == 4 && odd.allSatisfy(isUnknown))
}

@Test func theLimitsAndPlacesSayWhatTheContractDoes() {
    #expect(Blocks.Limits.rowsBlockItemsMax == 12)
    #expect(Blocks.places[.page]?.perPage == 20)
    #expect(Blocks.places[.page]?.shown["rows"] == 6)
    #expect(Blocks.places[.glance]?.narrow["MetricBlock.items"]?["max"] == 2)
}
