import CoreImage.CIFilterBuiltins
import SwiftUI
import UIKit

/// A QR code of `text`, black modules on white whatever the appearance (a scanner needs the contrast). The highest
/// error correction, so a face over the middle still reads.
public struct QRCodeImage: View {
    let text: String

    public init(_ text: String) { self.text = text }

    public var body: some View {
        if let image = Self.render(text) {
            Image(uiImage: image).interpolation(.none).resizable().scaledToFit()
                .accessibilityLabel(Text("QR code"))
        } else {
            Color.clear
        }
    }

    static func render(_ text: String) -> UIImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "H"
        guard let output = filter.outputImage else { return nil }
        // One module is one pixel: scale up whole steps so the edges stay sharp.
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 10, y: 10))
        guard let cg = CIContext().createCGImage(scaled, from: scaled.extent) else { return nil }
        return UIImage(cgImage: cg)
    }
}
