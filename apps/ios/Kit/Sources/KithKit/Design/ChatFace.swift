import CryptoKit
import Intents
import SwiftUI
import UIKit

/// A chat's face as an `INImage`, shared by the notification extension (incoming donations) and the app (outgoing
/// donations): the avatar dark like the app icon, padded on the app background.
public enum ChatFace {
    /// SwiftUI draws on the main thread, and callers (the extension, a background task) may be on another one.
    public static func image(_ bot: Bot, members: [Bot]) -> INImage? {
        let png = Thread.isMainThread
            ? MainActor.assumeIsolated { render(bot, members: members) }
            : DispatchQueue.main.sync { MainActor.assumeIsolated { render(bot, members: members) } }
        return png.map { INImage(imageData: $0) }
    }

    /// The same face, drawn once per face version and kept as a PNG in the App Group, so a send (or the share extension)
    /// does not render again. Falls back to a fresh render when the container is unavailable.
    public static func cachedImage(_ bot: Bot, members: [Bot], computerId: String) -> INImage? {
        let faces = ([bot] + members).map { "\($0.id)|\($0.avatarColor)|\($0.avatarSource)|\($0.hqAgent ?? "")" }.joined(separator: ";")
        let version = SHA256.hash(data: Data(faces.utf8)).prefix(6).map { String(format: "%02x", $0) }.joined()
        let prefix = "\(computerId)_\(bot.id)_".replacingOccurrences(of: "/", with: "_")
        guard let dir = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: SharedStore.appGroup)?
            .appendingPathComponent("ChatFaces", isDirectory: true) else { return image(bot, members: members) }
        let file = dir.appendingPathComponent("\(prefix)\(version).png")
        if let data = try? Data(contentsOf: file) { return INImage(imageData: data) }
        let png = Thread.isMainThread
            ? MainActor.assumeIsolated { render(bot, members: members) }
            : DispatchQueue.main.sync { MainActor.assumeIsolated { render(bot, members: members) } }
        guard let png else { return nil }
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        // An older version of this chat's face is stale.
        for old in (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? [] where old.hasPrefix(prefix) && old.count == prefix.count + version.count + 4 {
            try? FileManager.default.removeItem(at: dir.appendingPathComponent(old))
        }
        try? png.write(to: file, options: .atomic)
        return INImage(imageData: png)
    }

    @MainActor private static func render(_ bot: Bot, members: [Bot]) -> Data? {
        let face = Group {
            if bot.isGroup { GroupAvatar(members: members, size: 88, still: true, id: bot.id) }
            else { CharacterAvatar(bot: bot, size: 88, still: true) }
        }
        .padding(20)
        .background(Palette.background)
        .environment(\.colorScheme, .dark)
        let renderer = ImageRenderer(content: face)
        renderer.scale = 2
        var png: Data?
        UITraitCollection(userInterfaceStyle: .dark).performAsCurrent { png = renderer.uiImage?.pngData() }
        return png
    }
}
