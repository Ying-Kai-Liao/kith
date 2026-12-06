import KithKit
import SwiftUI
import UIKit

/// The Scan tab: the camera, one hint, and a way to send a link to someone who isn't on Kith yet.
struct AddPeopleScan: View {
    @Bindable var model: AddPeopleModel
    @State private var access = CameraAccess.current
    @State private var torch = false
    @Environment(\.openURL) private var openURL

    private var demo: Bool {
        #if DEBUG
        DemoScreens.active
        #else
        false
        #endif
    }

    var body: some View {
        VStack(spacing: 0) {
            viewfinder
                .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
                .padding(.horizontal, 12).padding(.top, 6)
            footer
        }
        .task { await askForCamera() }
        .task(id: model.phase) {
            // A neutral line clears itself, and the camera reads again.
            guard case .line = model.phase else { return }
            try? await Task.sleep(for: .seconds(3))
            model.dismissResult()
        }
    }

    @ViewBuilder private var viewfinder: some View {
        ZStack {
            if access == .allowed && !demo {
                QRScannerView(active: model.phase == .idle, torch: torch) { text in Task { await model.scanned(text) } }
            } else {
                placeholder
            }
            Corners()
            if showsFlash { flashButton }
            VStack {
                Spacer()
                hint
            }
            .padding(.bottom, 18)
        }
        .frame(maxHeight: .infinity)
        .background(Color(white: 0.11))
    }

    /// Only with a live camera on a phone that has a torch: not denied, not the simulator, not a demo placeholder
    /// (the shot draws it anyway so the board's button is on screen).
    private var showsFlash: Bool { demo ? true : access == .allowed && CameraAccess.hasTorch }

    private var flashButton: some View {
        VStack {
            HStack {
                Spacer()
                Button { torch.toggle() } label: {
                    Image(systemName: "bolt.fill").font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(torch ? Color.yellow : .white)
                        .frame(width: 36, height: 36).background(.black.opacity(0.35), in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(torch ? "Turn the flash off" : "Turn the flash on"))
            }
            Spacer()
        }
        .padding(14)
    }

    @ViewBuilder private var hint: some View {
        if access == .denied {
            VStack(spacing: 10) {
                Text("Kith can't use the camera.").kithText(.body).foregroundStyle(.white)
                Button("Open Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                }
                .buttonStyle(.plain).font(.system(size: 14, weight: .semibold)).foregroundStyle(.black)
                .padding(.horizontal, 16).frame(height: 36).background(.white, in: Capsule())
            }
            .padding(.horizontal, 20)
        } else if case .line(let text) = model.phase {
            pill(text)
        } else {
            pill("Point at a Kith code")
        }
    }

    private func pill(_ text: String) -> some View {
        Text(text).font(.system(size: 13, weight: .medium)).foregroundStyle(.white)
            .padding(.horizontal, 13).padding(.vertical, 7)
            .background(.black.opacity(0.35), in: Capsule())
    }

    /// No camera to show (the simulator, a demo shot, no permission yet): a dim stand-in the same shape.
    private var placeholder: some View {
        RadialGradient(colors: [Color(white: 0.42), Color(white: 0.23), Color(white: 0.1)], center: .center, startRadius: 10, endRadius: 520)
    }

    private var footer: some View {
        HStack(spacing: 4) {
            Text("Not on Kith yet?").kithText(.secondary).foregroundStyle(Palette.muted)
            if let link = model.mine.flatMap({ URL(string: $0.link) }) {
                ShareLink(item: link, preview: SharePreview("Add \(model.myName ?? "me") on Kith")) {
                    Text("Share my link").font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Palette.ink).underline()
                }
            } else {
                Button("Share my link") { model.tab = .code }
                    .buttonStyle(.plain).font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Palette.ink).underline()
            }
        }
        .padding(.top, 14).padding(.bottom, 30)
    }

    private func askForCamera() async {
        if demo { return }
        if access == .unknown { access = await CameraAccess.request() }
    }
}

/// The four corner marks of the viewfinder.
private struct Corners: View {
    var body: some View {
        GeometryReader { geo in
            let box = min(geo.size.width, geo.size.height) * 0.62
            let rect = CGRect(x: (geo.size.width - box) / 2, y: (geo.size.height - box) / 2 - 20, width: box, height: box)
            Path { p in
                let arm: CGFloat = 30
                for (x, dx) in [(rect.minX, 1.0), (rect.maxX, -1.0)] {
                    for (y, dy) in [(rect.minY, 1.0), (rect.maxY, -1.0)] {
                        p.move(to: CGPoint(x: x, y: y + dy * arm))
                        p.addLine(to: CGPoint(x: x, y: y))
                        p.addLine(to: CGPoint(x: x + dx * arm, y: y))
                    }
                }
            }
            .stroke(.white.opacity(0.9), style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round))
        }
        .allowsHitTesting(false)
    }
}
