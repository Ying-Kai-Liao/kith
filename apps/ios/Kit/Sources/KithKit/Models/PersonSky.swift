import Foundation

/// The drawn face of someone with no photo (designer group-people): a sky picked by the person's key, with the first
/// letter of their name. The Mac and web app use the same formula, so a person looks the same on every screen.
public enum PersonSky {
    /// The owner has no key: every app seeds them with this word.
    public static let ownerSeed = "owner"
    /// How many skies there are (`SkyPreset.all`).
    public static let count: UInt32 = 8
    /// The skies the letter is white on; ink on the others.
    public static let darkSkies: Set<String> = ["night", "dusk", "twilight"]

    /// FNV-1a, 32 bit, over the UTF-8 of the seed.
    public static func hash(_ seed: String) -> UInt32 {
        seed.utf8.reduce(0x811C_9DC5) { ($0 ^ UInt32($1)) &* 0x0100_0193 }
    }

    public static func index(_ seed: String) -> Int { Int(hash(seed) % count) }

    /// The first character of the name; nil for a stand-in ("A guest", "No name yet"), whose initial is nobody's.
    public static func letter(_ name: String) -> String? {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard PersonName.isName(name), !standIns.contains(name.lowercased()) else { return nil }
        return name.first.map { String($0).uppercased() }
    }

    private static let standIns: Set<String> = ["the owner", "this person", "deleted account"]
}
