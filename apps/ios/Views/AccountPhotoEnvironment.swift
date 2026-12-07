import KithUI
import SwiftUI

/// Hands the account's photo to the Kit views that show "you" (`YouFace`). Reads it here, inside the body, so a
/// photo that changes while the sheet is open reaches those views.
struct AccountPhotoEnvironment<Content: View>: View {
    @Environment(AccountSession.self) private var account
    @ViewBuilder let content: Content

    private var photoURL: URL? {
        #if DEBUG
        // The `people-code-photo` screenshot has no Clerk account: a picture drawn on disk stands in, so CI never needs the network.
        if DemoScreens.name == "people-code-photo" { return Self.demoPhoto }
        #endif
        return account.avatarURL
    }

    #if DEBUG
    private static let demoPhoto: URL? = {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("demo-account-photo.png")
        let size = CGSize(width: 256, height: 256)
        let image = UIGraphicsImageRenderer(size: size).image { context in
            let colors = [UIColor(red: 0.96, green: 0.62, blue: 0.35, alpha: 1).cgColor, UIColor(red: 0.85, green: 0.25, blue: 0.45, alpha: 1).cgColor]
            if let gradient = CGGradient(colorsSpace: nil, colors: colors as CFArray, locations: [0, 1]) {
                context.cgContext.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: size.width, y: size.height), options: [])
            }
            UIColor.white.setFill()
            context.cgContext.fillEllipse(in: CGRect(x: 88, y: 56, width: 80, height: 80))
            context.cgContext.fillEllipse(in: CGRect(x: 48, y: 150, width: 160, height: 160))
        }
        guard let data = image.pngData(), (try? data.write(to: url)) != nil else { return nil }
        return url
    }()
    #endif

    var body: some View {
        content.environment(\.accountPhotoURL, photoURL)
    }
}
