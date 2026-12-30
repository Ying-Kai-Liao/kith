import KithKit
import SwiftUI

/// A photo a face may show: which one, and who loads it.
public struct PersonPicture: Equatable, Sendable {
    let ref: PersonPhotoRef
    let photos: PersonPhotos

    public static func == (a: Self, b: Self) -> Bool { a.ref == b.ref && a.photos === b.photos }
}

/// A person's face, the one everywhere a person shows: their photo, else a piece of sky with the first letter of their
/// name (designer group-people). `id` seeds the sky: the person's key, `owner` for the owner, else their account id.
public struct PersonFace: View {
    let name: String
    let id: String
    var size: CGFloat = 30
    var faded = false
    var picture: PersonPicture?
    @State private var loaded: (hash: String, image: UIImage)?
    @Environment(\.displayScale) private var scale
    @Environment(\.colorScheme) private var scheme

    public init(name: String, id: String, size: CGFloat = 30, faded: Bool = false, picture: PersonPicture? = nil) {
        self.name = name
        self.id = id
        self.size = size
        self.faded = faded
        self.picture = picture
    }

    private var pixels: Int { Int((size * scale).rounded(.up)) }

    /// Only ever the photo of the hash asked for now: a changed photo never shows the old one again.
    private var image: UIImage? {
        guard let picture else { return nil }
        if let ready = picture.photos.ready(picture.ref, pixels: pixels) { return ready }
        return loaded?.hash == picture.ref.hash ? loaded?.image : nil
    }

    public var body: some View {
        Group {
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                sky
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay(Circle().strokeBorder(scheme == .dark ? Color.white.opacity(0.16) : Color(hex: 0x14161B).opacity(0.12), lineWidth: 0.5))
        .opacity(faded ? 0.5 : 1)
        .accessibilityHidden(true)
        // `epoch` moves on a new connection, so a face that failed offline asks once more.
        .task(id: picture.map { "\($0.ref.hash)/\($0.photos.epoch)" }) {
            guard let picture, let image = await picture.photos.image(picture.ref, pixels: pixels) else { return }
            loaded = (picture.ref.hash, image)
        }
    }

    private var sky: some View {
        let preset = SkyPreset.all[PersonSky.index(id)]
        return SkyPresetArt(preset: preset, size: size, cloudStrength: 0.5)
            .overlay {
                if let letter = PersonSky.letter(name) {
                    Text(letter)
                        .font(KithFonts.inter(fixed: size * 0.42))
                        .foregroundStyle(PersonSky.darkSkies.contains(preset.name) ? Color.white : Color(hex: 0x14161B))
                }
            }
    }
}
