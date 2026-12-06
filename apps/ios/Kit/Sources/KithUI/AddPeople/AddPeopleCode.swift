import KithKit
import SwiftUI

/// The My code tab: this account's code as a QR with its sky in the middle, a button to send the same code as a link, and
/// a more menu with Reset my code.
struct AddPeopleCode: View {
    @Bindable var model: AddPeopleModel
    @State private var confirmingReset = false
    @Environment(\.colorScheme) private var scheme

    private var face: some View { SkyPatch(id: model.myUserId ?? "me", size: 64, isYou: true) }

    var body: some View {
        VStack(spacing: 18) {
            VStack(spacing: 10) {
                if let name = model.myName { Text(name).font(.system(size: 20, weight: .bold)).foregroundStyle(Palette.ink) }
                qr
                Text(model.myName.map { "Scan to add \($0) on Kith" } ?? "Scan to add me on Kith")
                    .kithText(.secondary).foregroundStyle(Palette.muted)
            }
            .padding(.horizontal, 18).padding(.bottom, 18).padding(.top, 44)
            .frame(maxWidth: .infinity)
            // Raised off the sheet in both appearances: white on the light sheet, the panel surface on the dark one.
            .background(scheme == .dark ? Palette.panel : Palette.background, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .overlay(alignment: .top) { face.offset(y: -32) }
            .shadow(color: .black.opacity(0.1), radius: 15, y: 6)
            actions
            if model.resetFailed {
                Text("Couldn't reset. Check your connection and try again.").kithText(.secondary).foregroundStyle(Palette.danger)
            }
            Spacer()
        }
        .padding(.horizontal, 26).padding(.top, 48)
        .confirmationDialog("Reset my code?", isPresented: $confirmingReset, titleVisibility: .visible) {
            Button("Reset my code", role: .destructive) { Task { await model.reset() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The old code and link stop working. People you already added stay.")
        }
    }

    @ViewBuilder private var qr: some View {
        if let mine = model.mine {
            QRCodeImage(mine.link)
                .frame(width: 196, height: 196)
                .overlay { SkyPatch(id: model.myUserId ?? "me", size: 40, isYou: true).padding(4).background(.white, in: Circle()) }
                .opacity(model.resetting ? 0.3 : 1)
        } else if model.mineFailed {
            Button("Couldn't load your code. Try again") { Task { await model.loadMine() } }
                .buttonStyle(.plain).kithText(.secondary).foregroundStyle(Palette.muted).frame(width: 196, height: 196)
        } else {
            ProgressView().frame(width: 196, height: 196)
        }
    }

    private var actions: some View {
        HStack(spacing: 10) {
            if let link = model.mine.flatMap({ URL(string: $0.link) }) {
                ShareLink(item: link, preview: SharePreview("Add \(model.myName ?? "me") on Kith")) { shareLabel }
            } else {
                shareLabel.opacity(0.4)
            }
            Menu {
                Button("Reset my code", systemImage: "arrow.counterclockwise", role: .destructive) { confirmingReset = true }
            } label: {
                Image(systemName: "ellipsis").font(.system(size: 16, weight: .semibold)).foregroundStyle(Palette.ink)
                    .frame(width: 44, height: 44).overlay(Circle().strokeBorder(Palette.border, lineWidth: 1))
            }
            .disabled(model.mine == nil || model.resetting)
            .accessibilityLabel(Text("More"))
        }
    }

    private var shareLabel: some View {
        Label("Share my link", systemImage: "square.and.arrow.up").font(.system(size: 15, weight: .semibold))
            .foregroundStyle(Palette.background).padding(.horizontal, 18).frame(height: 44)
            .background(Palette.ink, in: Capsule())
    }
}
