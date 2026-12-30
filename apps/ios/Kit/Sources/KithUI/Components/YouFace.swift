import KithKit
import SwiftUI

public extension EnvironmentValues {
    /// This account's profile photo, handed in by the app target; nil when there is none.
    @Entry var accountPhotoURL: URL? = nil
    /// This account's own name, handed in the same way; nil when it has none.
    @Entry var accountName: String? = nil
}

/// "You" as a face: the account's photo when the app has one, else the sky patch. The sky also stands in while
/// the photo loads or fails, so a slow or broken picture never leaves a hole.
public struct YouFace: View {
    let id: String
    let size: CGFloat
    @Environment(\.accountPhotoURL) private var photoURL

    public init(id: String, size: CGFloat) {
        self.id = id
        self.size = size
    }

    public var body: some View {
        if let photoURL {
            AsyncImage(url: photoURL) { phase in
                if let image = phase.image {
                    image.resizable().scaledToFill()
                        .frame(width: size, height: size)
                        .clipShape(Circle())
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: size >= 40 ? 1.5 : 1))
                        .kithBotShadow()
                } else {
                    sky
                }
            }
        } else {
            sky
        }
    }

    private var sky: some View { SkyPatch(id: id, size: size, isYou: true) }
}
