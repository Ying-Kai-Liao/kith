import PhotosUI
import SwiftUI
import UIKit

/// Opens a screen's photo picker. The screen holds it in `@State` and only calls `open()`: `isPresented` is read by the
/// modifier below and nowhere in the screen's own body, so tapping Photos does not rebuild the screen behind the picker.
@MainActor @Observable
public final class PhotoPickerPresenter {
    public var isPresented = false
    public init() {}

    /// A second tap while the picker is up changes nothing.
    public func open() {
        if !isPresented { isPresented = true }
    }
}

/// Owns the selection, so a pick does not touch the screen's state either.
private struct AttachmentPhotoPicker: ViewModifier {
    @Bindable var presenter: PhotoPickerPresenter
    let onPick: ([PhotosPickerItem]) -> Void
    @State private var selection: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .photosPicker(isPresented: $presenter.isPresented, selection: $selection, maxSelectionCount: 10, matching: .images)
            .onChange(of: selection) { _, items in
                guard !items.isEmpty else { return }
                // Cleared, so the same photo can be picked again.
                selection = []
                onPick(items)
            }
    }
}

/// Whether the clipboard holds something Paste can attach. Asking the pasteboard is a synchronous call to another process,
/// so it is asked when the answer can have changed and kept here, never from a body.
@MainActor @Observable
final class PasteAvailability {
    private(set) var available = false
    @ObservationIgnored private let check: @MainActor () -> Bool

    /// Only the `has*` questions: reading the contents raises the system's paste prompt.
    init(check: @escaping @MainActor () -> Bool = { UIPasteboard.general.hasImages || UIPasteboard.general.hasURLs }) {
        self.check = check
    }

    func refresh() {
        let now = check()
        if now != available { available = now }
    }
}

/// `changedNotification` covers copies made in this app; one made in another app is seen on becoming active.
private struct PasteTracking: ViewModifier {
    let paste: PasteAvailability

    func body(content: Content) -> some View {
        content
            .onAppear { paste.refresh() }
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in paste.refresh() }
            .onReceive(NotificationCenter.default.publisher(for: UIPasteboard.changedNotification).receive(on: DispatchQueue.main)) { _ in
                paste.refresh()
            }
    }
}

extension View {
    /// The attachment photo picker: up to 10 images.
    public func attachmentPhotoPicker(_ presenter: PhotoPickerPresenter, onPick: @escaping ([PhotosPickerItem]) -> Void) -> some View {
        modifier(AttachmentPhotoPicker(presenter: presenter, onPick: onPick))
    }

    func tracksPaste(_ paste: PasteAvailability) -> some View {
        modifier(PasteTracking(paste: paste))
    }
}
