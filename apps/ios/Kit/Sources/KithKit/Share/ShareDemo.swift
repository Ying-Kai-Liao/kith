#if DEBUG
import SwiftUI
import UIKit

/// The `share-ext-*` demo shots: the share extension's composer (a separate process the simulator can't open from a
/// share sheet) shown over the app, as `<opening>-<content>` (`pick` | `to` | `to-macs`, then `link`, `photo`,
/// `photos`, `video`, `mixed`, `text`, `big`, `empty`).
public enum ShareDemo {
    public struct Shot {
        public let content: ShareContent
        public let preselect: Bool
        public let twoMacs: Bool
    }

    @MainActor
    public static func shot(_ name: String) -> Shot? {
        let parts = name.replacingOccurrences(of: "share-ext-", with: "").split(separator: "-", maxSplits: 1).map(String.init)
        var opening = parts.first ?? "pick"
        var kind = parts.count > 1 ? parts[1] : "link"
        if opening == "to", kind.hasPrefix("macs-") {
            opening = "to-macs"
            kind = String(kind.dropFirst(5))
        }
        return Shot(content: content(kind), preselect: opening.hasPrefix("to"), twoMacs: opening == "to-macs")
    }

    @MainActor
    static func content(_ kind: String) -> ShareContent {
        let link = URL(string: "https://www.example.com/journal/slow-mornings-and-small-wins")
        switch kind {
        case "photo": return ShareContent(media: [photo(0, wide: true)])
        case "photos": return ShareContent(media: (0..<5).map { photo($0) })
        case "video": return ShareContent(media: [video(0, seconds: 42)])
        case "mixed": return ShareContent(media: [photo(0), photo(1), video(2, seconds: 125)])
        case "big": return ShareContent(media: [photo(0), ShareMedia(kind: .video, name: "trip.mov", size: ShareLimits.maxFileBytes * 3, file: nil)])
        case "text": return ShareContent(text: "Pick up oat milk, the good bread and something for Sam's birthday on the way home.", media: [])
        case "empty": return ShareContent(media: [])
        default: return ShareContent(link: link, title: "Slow mornings and small wins", media: [])
        }
    }

    private static func photo(_ index: Int, wide: Bool = false) -> ShareMedia {
        ShareMedia(kind: .image, name: "IMG_\(1200 + index).jpg", size: 2_000_000, file: file(index, .image), thumbnail: picture(index, wide: wide))
    }

    private static func video(_ index: Int, seconds: TimeInterval) -> ShareMedia {
        ShareMedia(kind: .video, name: "IMG_\(1200 + index).mov", size: 30_000_000, file: file(index, .video),
                   thumbnail: picture(index + 3, wide: true), duration: seconds)
    }

    private static func file(_ index: Int, _ kind: ShareAttachment.Kind) -> ShareAttachment {
        ShareAttachment(name: "demo-\(index)", path: "demo/\(index)", kind: kind, size: 1)
    }

    /// A soft two-colour gradient with a horizon, standing in for a photo.
    private static func picture(_ index: Int, wide: Bool) -> UIImage {
        let palettes: [(UIColor, UIColor)] = [
            (UIColor(red: 0.98, green: 0.73, blue: 0.51, alpha: 1), UIColor(red: 0.42, green: 0.34, blue: 0.62, alpha: 1)),
            (UIColor(red: 0.55, green: 0.80, blue: 0.86, alpha: 1), UIColor(red: 0.16, green: 0.36, blue: 0.52, alpha: 1)),
            (UIColor(red: 0.74, green: 0.86, blue: 0.55, alpha: 1), UIColor(red: 0.18, green: 0.45, blue: 0.33, alpha: 1)),
            (UIColor(red: 0.96, green: 0.60, blue: 0.62, alpha: 1), UIColor(red: 0.50, green: 0.23, blue: 0.40, alpha: 1)),
            (UIColor(red: 0.85, green: 0.80, blue: 0.95, alpha: 1), UIColor(red: 0.35, green: 0.30, blue: 0.70, alpha: 1)),
            (UIColor(red: 0.99, green: 0.88, blue: 0.55, alpha: 1), UIColor(red: 0.80, green: 0.40, blue: 0.20, alpha: 1)),
        ]
        let (top, bottom) = palettes[index % palettes.count]
        let size = wide ? CGSize(width: 640, height: 360) : CGSize(width: 480, height: 480)
        return UIGraphicsImageRenderer(size: size).image { context in
            let colors = [top.cgColor, bottom.cgColor] as CFArray
            if let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors, locations: [0, 1]) {
                context.cgContext.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: size.width * 0.3, y: size.height), options: [])
            }
            UIColor.white.withAlphaComponent(0.22).setFill()
            context.cgContext.fillEllipse(in: CGRect(x: size.width * 0.58, y: size.height * 0.16, width: size.width * 0.2, height: size.width * 0.2))
            UIColor.black.withAlphaComponent(0.18).setFill()
            context.cgContext.fill(CGRect(x: 0, y: size.height * 0.68, width: size.width, height: size.height * 0.32))
        }
    }
}
#endif
