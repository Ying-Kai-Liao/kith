import KithKit
import SwiftUI
import UIKit

/// The reader's own profile photo and the app's picker for it, which live in the app target. The app sets it at its
/// root while someone is signed in; nil elsewhere, where the line has no button.
public struct ProfilePhotoChange: Sendable {
    var photo: @MainActor () -> URL?
    var picker: @MainActor () -> AnyView

    public init(photo: @escaping @MainActor () -> URL?, picker: @escaping @MainActor () -> AnyView) {
        self.photo = photo
        self.picker = picker
    }
}

public extension EnvironmentValues {
    @Entry var profilePhotoChange: ProfilePhotoChange? = nil
}

/// "Everyone in your groups now sees your photo" with the reader's face, and "Change photo" (designer group-people,
/// part 9). `seen` is called once the line has been on screen for a second.
struct PhotoNoticeLine: View {
    let room: String
    let seen: () -> Void
    /// Nil without a picker: no button.
    let change: (() -> Void)?
    @Environment(BotStore.self) private var model
    @Environment(\.profilePhotoChange) private var profile

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 7) {
                face.accessibilityHidden(true)
                Text(PhotoNotice.words).font(KithFonts.inter(13, relativeTo: .footnote)).foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let change {
                Button(action: change) {
                    Text(PhotoNotice.change).font(KithFonts.inter(13, semibold: true, relativeTo: .footnote)).foregroundStyle(Palette.ink)
                        .padding(.top, 3).padding(.horizontal, 16)
                        .frame(minHeight: 44, alignment: .top)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .multilineTextAlignment(.center)
        .background(PhotoNoticeProbe(seen: seen))
        .frame(maxWidth: .infinity)
        .padding(.top, 16)
    }

    /// The account's picture as it is now, so a change shows at once; the computer's copy (what the group sees) until it
    /// loads, or where the app hands in none.
    @ViewBuilder private var face: some View {
        let own = model.ownFace(in: room, name: "")
        let held = PersonFace(name: own.name, id: own.seed, size: 20, picture: model.picture(own, in: room), sky: own.sky)
        if let url = profile?.photo() {
            AsyncImage(url: url) { $0.resizable().scaledToFill() } placeholder: { held }
                .frame(width: 20, height: 20).clipShape(Circle())
        } else {
            held
        }
    }
}

/// Times how long the line is really in view. `onAppear` is not enough: the list makes rows before they scroll in, and
/// a sheet or the composer can lie over one.
private struct PhotoNoticeProbe: UIViewRepresentable {
    let seen: () -> Void

    func makeUIView(context: Context) -> Probe {
        let view = Probe()
        view.isUserInteractionEnabled = false
        view.seen = seen
        return view
    }

    func updateUIView(_ view: Probe, context: Context) { view.seen = seen }

    final class Probe: UIView {
        var seen: () -> Void = {}
        private var watch: Task<Void, Never>?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            watch?.cancel()
            watch = nil
            guard window != nil else { return }
            watch = Task { [weak self] in
                var dwell = PhotoNoticeDwell()
                while !Task.isCancelled {
                    guard let self else { return }
                    if dwell.tick(visible: self.inView, at: .now) { return self.seen() }
                    try? await Task.sleep(for: .milliseconds(200))
                }
            }
        }

        /// The app is active, the whole line is between the bars and the composer, and nothing is over it.
        private var inView: Bool {
            guard let window, window.windowScene?.activationState == .foregroundActive else { return false }
            var above = superview
            while let view = above, !(view is UIScrollView) { above = view.superview }
            guard let list = above as? UIScrollView else { return false }
            let clear = list.bounds.inset(by: list.adjustedContentInset).insetBy(dx: -1, dy: -1)
            guard clear.contains(convert(bounds, to: list)) else { return false }
            // A sheet, dialog or cover takes the touch instead of the list.
            let hit = window.hitTest(convert(CGPoint(x: bounds.midX, y: bounds.midY), to: window), with: nil)
            return hit?.isDescendant(of: list) == true
        }
    }
}

extension ThreadView {
    /// The demos have no account: nothing is remembered between shots.
    private var photoTold: Bool { !DemoScreens.active && model.storage.photoTold }

    func updatePhotoNotice() {
        photoNotice.update(chat: botId, here: model.photoHere(botId), told: photoTold)
    }

    /// The line has been read: told for good, and it stays where it is from now.
    func countPhotoNotice() {
        // A name step may have said it since the line came up.
        updatePhotoNotice()
        guard photoNotice.chat == botId, photoNotice.mark == nil else { return }
        if !DemoScreens.active { model.storage.photoTold = true }
        let entries = model.allEntries(botId)
        let unsent = Set(entries.map(\.id).filter { $0.hasPrefix("local-") })
        let newest = entries.filter { !unsent.contains($0.id) }.map(\.createdAt).max()
        photoNotice.count(.init(after: newest ?? Int64(Date().timeIntervalSince1970 * 1000), pending: unsent))
    }

    func photoNoticeRow() -> ConversationRow {
        ConversationRow("photo-notice", trails: true, isAside: true) {
            PhotoNoticeLine(room: botId, seen: { countPhotoNotice() }, change: profilePhoto == nil ? nil : {
                // Pressing it is reading it, however soon.
                countPhotoNotice()
                changingPhoto = true
            })
        }
    }

    /// Where the line goes among the chat's rows; nil while it is not up.
    func photoNoticeIndex(in items: [ChatItem]) -> Int? {
        guard photoNotice.chat == botId else { return nil }
        return photoNotice.index(in: items.map { item in
            func ms(_ date: Date) -> Int64 { Int64((date.timeIntervalSince1970 * 1000).rounded()) }
            switch item.kind {
            case .entry(let e, _): return (e.createdAt, e.id.hasPrefix("local-") ? e.id : nil)
            case .separator(let date): return (ms(date), nil)
            case .exchanges(let group): return (ms(group.date), nil)
            case .topic(let group), .subject(let group): return (ms(group.date), nil)
            case .topicDivider: return (nil, nil)
            }
        })
    }
}
