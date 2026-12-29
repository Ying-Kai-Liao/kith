import KithKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

/// Files in messages: preparing picked, pasted and dropped files, and showing sent ones.

extension OutgoingFile {
    /// Images the agents can't all read (HEIC, TIFF, BMP…) become JPEG, upright.
    static func prepared(name: String, data: Data) -> OutgoingFile {
        let ext = (name as NSString).pathExtension.lowercased()
        guard ["heic", "heif", "tif", "tiff", "bmp"].contains(ext) || (ext.isEmpty && ImageData.isImage(data)),
              let jpeg = ImageData.jpeg(data) else { return OutgoingFile(name: name, data: data) }
        let base = (name as NSString).deletingPathExtension
        return OutgoingFile(name: (base.isEmpty ? "image" : base) + ".jpg", data: jpeg)
    }

    /// A name for a file that came without one (pasted or dragged image data).
    static func unnamed(_ ext: String) -> String {
        "pasted-\(Int(Date.now.timeIntervalSince1970)).\(ext)"
    }
}

/// Anything dropped or pasted: a file, or bare image data.
struct PickedFile: Transferable {
    let file: OutgoingFile

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { received in
            PickedFile(file: .prepared(name: received.file.lastPathComponent, data: try Data(contentsOf: received.file)))
        }
        DataRepresentation(importedContentType: .image) { data in
            PickedFile(file: .prepared(name: OutgoingFile.unnamed(ImageData.isPNG(data) ? "png" : "jpg"), data: data))
        }
    }

    /// Loads what item providers (pasteboard, drops) carry.
    @MainActor static func load(_ providers: [NSItemProvider]) async -> [OutgoingFile] {
        var files: [OutgoingFile] = []
        for provider in providers {
            let file: OutgoingFile? = await withCheckedContinuation { done in
                _ = provider.loadTransferable(type: PickedFile.self) { done.resume(returning: try? $0.get().file) }
            }
            if let file { files.append(file) }
        }
        return files
    }
}

enum ImageData {
    static func isImage(_ data: Data) -> Bool {
        CGImageSourceCreateWithData(data as CFData, nil).map { CGImageSourceGetCount($0) > 0 } ?? false
    }

    static func isPNG(_ data: Data) -> Bool { data.starts(with: [0x89, 0x50, 0x4E, 0x47]) }

    /// A downscaled, upright image (`maxPixels` on the long side).
    static func thumbnail(_ data: Data, maxPixels: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixels,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    static func jpeg(_ data: Data) -> Data? {
        guard let image = thumbnail(data, maxPixels: 4096) else { return nil }
        let out = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(out, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        return CGImageDestinationFinalize(dest) ? out as Data : nil
    }
}

/// The symbol for a file by its extension.
enum AttachmentIcon {
    static func symbol(_ name: String) -> String {
        switch (name as NSString).pathExtension.lowercased() {
        case "png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "bmp": "photo"
        case "pdf": "doc.richtext"
        case "zip", "gz", "tar", "7z": "doc.zipper"
        case "mov", "mp4", "m4v": "film"
        case "mp3", "m4a", "wav", "aac": "waveform"
        default: "doc"
        }
    }
}

/// Files sent with a message: images as pictures (tap for full size), other files as cards.
/// On the sender's side unless `leading` (another person's message).
struct AttachmentList: View {
    let attachments: [Attachment]
    let botId: String
    var leading = false
    @State private var viewing: Attachment?
    @Environment(BotStore.self) private var model

    private var fill: Color { leading ? Palette.bubbleAgent : Palette.bubbleUser }

    var body: some View {
        VStack(alignment: leading ? .leading : .trailing, spacing: 4) {
            let images = attachments.filter(\.isImage)
            let grouped = images.count >= 2
            if grouped {
                ImageGrid(images: images.map { file in
                    GalleryImage(id: file.id, name: file.name) { [model, botId] in await model.attachmentData(file, bot: botId) }
                }, trailing: !leading, fill: fill)
            }
            ForEach(grouped ? attachments.filter { !$0.isImage } : attachments) { file in
                if file.isImage {
                    AttachmentImage(file: file, botId: botId, maxPixels: 720)
                        .frame(maxWidth: 220, maxHeight: 280)
                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .contentShape(Rectangle())
                        .onTapGesture { viewing = file }
                        .accessibilityLabel(file.name)
                        .accessibilityAddTraits(.isButton)
                } else {
                    card(file)
                }
            }
        }
        .kithSheet(item: $viewing) { file in
            VStack(spacing: 0) {
                ModalHeader(file.name)
                AttachmentImage(file: file, botId: botId, maxPixels: 4096)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .padding(12)
            }
            .background(Palette.background)
        }
    }

    private func card(_ file: Attachment) -> some View {
        HStack(spacing: 8) {
            Image(systemName: AttachmentIcon.symbol(file.name))
                .font(.system(size: 16))
                .foregroundStyle(Palette.secondary)
            VStack(alignment: .leading, spacing: 1) {
                Text(file.name)
                    .font(.subheadline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(ByteCountFormatter.string(fromByteCount: file.size, countStyle: .file))
                    .font(.caption2)
                    .foregroundStyle(Palette.tertiary)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(fill, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

/// A sent image, fetched from the computer once and then read from the cache.
private struct AttachmentImage: View {
    let file: Attachment
    let botId: String
    let maxPixels: Int
    @Environment(BotStore.self) private var model
    @State private var image: CGImage?

    var body: some View {
        Group {
            if let image {
                Image(decorative: image, scale: 1).resizable().aspectRatio(contentMode: .fit)
            } else {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(Palette.bubbleUser)
                    .frame(width: 160, height: 120)
                    .overlay { Image(systemName: "photo").foregroundStyle(Palette.tertiary) }
            }
        }
        .task(id: file.id) {
            guard let data = await model.attachmentData(file, bot: botId) else { return }
            let size = maxPixels
            image = await Task.detached { ImageData.thumbnail(data, maxPixels: size) }.value
        }
    }
}
