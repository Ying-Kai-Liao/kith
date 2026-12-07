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
