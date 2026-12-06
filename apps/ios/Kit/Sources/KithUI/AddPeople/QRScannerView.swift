import AVFoundation
import SwiftUI
import UIKit

/// The camera as the Scan tab's viewfinder: reads QR codes and hands each one's text to `onCode`. It owns nothing else; the
/// permission, the placeholder and the corner marks are the Scan tab's.
struct QRScannerView: UIViewRepresentable {
    let active: Bool
    let onCode: @MainActor (String) -> Void

    func makeUIView(context: Context) -> PreviewView {
        let view = PreviewView()
        view.previewLayer.videoGravity = .resizeAspectFill
        context.coordinator.attach(to: view)
        return view
    }

    func updateUIView(_ view: PreviewView, context: Context) {
        context.coordinator.onCode = onCode
        context.coordinator.setRunning(active)
    }

    static func dismantleUIView(_ view: PreviewView, coordinator: Coordinator) { coordinator.setRunning(false) }

    func makeCoordinator() -> Coordinator { Coordinator() }

    final class PreviewView: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        var previewLayer: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    }

    final class Coordinator: NSObject, AVCaptureMetadataOutputObjectsDelegate, @unchecked Sendable {
        var onCode: @MainActor (String) -> Void = { _ in }
        private let session = AVCaptureSession()
        private let queue = DispatchQueue(label: "kith.qr-scan")
        private var configured = false

        func attach(to view: PreviewView) {
            view.previewLayer.session = session
            queue.async { [self] in
                guard !configured, let device = AVCaptureDevice.default(for: .video),
                      let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) else { return }
                session.addInput(input)
                let output = AVCaptureMetadataOutput()
                guard session.canAddOutput(output) else { return }
                session.addOutput(output)
                output.setMetadataObjectsDelegate(self, queue: .main)
                output.metadataObjectTypes = [.qr]
                configured = true
            }
        }

        func setRunning(_ run: Bool) {
            queue.async { [self] in
                if run, !session.isRunning { session.startRunning() }
                if !run, session.isRunning { session.stopRunning() }
            }
        }

        func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
            guard let text = (objects.first as? AVMetadataMachineReadableCodeObject)?.stringValue else { return }
            MainActor.assumeIsolated { onCode(text) }
        }
    }
}

/// Whether this phone may use the camera: what the Scan tab shows before the viewfinder.
enum CameraAccess {
    case unknown, allowed, denied, none

    /// The simulator and a phone without a camera have none: the tab draws its placeholder instead.
    static var current: CameraAccess {
        guard AVCaptureDevice.default(for: .video) != nil else { return .none }
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: return .allowed
        case .notDetermined: return .unknown
        default: return .denied
        }
    }

    static func request() async -> CameraAccess {
        await AVCaptureDevice.requestAccess(for: .video) ? .allowed : .denied
    }
}
