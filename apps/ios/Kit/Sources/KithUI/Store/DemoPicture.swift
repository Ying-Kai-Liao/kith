#if DEBUG
import KithKit
import UIKit

extension BotStore {
    /// A picture for a demo message, drawn here and served like an unsent file, so no computer is asked for it.
    func demoPicture() -> [String: Any] {
        let size = CGSize(width: 640, height: 440)
        let data = UIGraphicsImageRenderer(size: size).jpegData(withCompressionQuality: 0.8) { context in
            UIColor.systemTeal.setFill()
            context.fill(CGRect(origin: .zero, size: size))
            UIColor.systemYellow.setFill()
            context.cgContext.fillEllipse(in: CGRect(x: 420, y: 60, width: 120, height: 120))
            UIColor.systemIndigo.setFill()
            context.fill(CGRect(x: 90, y: 200, width: 300, height: 240))
        }
        let file = OutgoingFile(name: "booth.jpg", data: data)
        outgoingFiles["demo-picture"] = [file]
        return ["id": file.id.uuidString, "name": file.name, "size": data.count]
    }
}
#endif
