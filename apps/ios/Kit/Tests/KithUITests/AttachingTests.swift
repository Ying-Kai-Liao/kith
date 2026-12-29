import Observation
import SwiftUI
import XCTest
@testable import KithUI

/// `onChange` is `@Sendable`; everything here runs on the main actor.
private final class Notified: @unchecked Sendable {
    var count = 0
}

@MainActor
private final class Clipboard {
    var holdsSomething = false
}

@MainActor
final class AttachingTests: XCTestCase {
    private final class Count {
        var owner = 0
        var presenter: PhotoPickerPresenter?
    }

    /// A screen as the three use the presenter: held in `@State`, never read in its own body.
    private struct Owner: View {
        let count: Count
        @State private var picker = PhotoPickerPresenter()
        var body: some View {
            count.owner += 1
            count.presenter = picker
            return Text("screen").attachmentPhotoPicker(picker) { _ in }
        }
    }

    /// The control: a screen that does read it is rebuilt, so the count above can tell the two apart.
    private struct Reader: View {
        let count: Count
        @State private var picker = PhotoPickerPresenter()
        var body: some View {
            count.owner += 1
            count.presenter = picker
            return Text(picker.isPresented ? "open" : "closed")
        }
    }

    private func settle() async throws { try await Task.sleep(for: .milliseconds(300)) }

    private func bodiesRunByOpening(_ view: (Count) -> some View) async throws -> Int {
        let count = Count()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        window.rootViewController = UIHostingController(rootView: view(count))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await settle()
        let before = count.owner
        XCTAssertGreaterThan(before, 0)
        let presenter = try XCTUnwrap(count.presenter)
        presenter.open()
        try await settle()
        XCTAssertTrue(presenter.isPresented)
        let runs = count.owner - before
        presenter.isPresented = false
        try await settle()
        return runs
    }

    func testOpeningThePickerDoesNotRebuildTheScreenThatOwnsIt() async throws {
        let owner = try await bodiesRunByOpening { Owner(count: $0) }
        let reader = try await bodiesRunByOpening { Reader(count: $0) }
        XCTAssertEqual(owner, 0)
        XCTAssertGreaterThan(reader, 0)
    }

    /// A child as Composer is: made again each time its parent's body runs.
    private struct Box: View {
        let count: Count
        @StateObject private var parts = ComposerParts()
        var body: some View {
            count.owner += 1
            return Text(parts.paste.available ? "paste" : "box")
        }
    }

    private struct Parent: View {
        let count: Count
        let presenter: PhotoPickerPresenter
        var body: some View {
            VStack {
                Text(presenter.isPresented ? "open" : "closed")
                Box(count: count)
            }
        }
    }

    /// The picker opening runs the chat's body; the box under it must not follow.
    func testAParentRunningAgainDoesNotRebuildTheBoxHoldingItsParts() async throws {
        let count = Count()
        let presenter = PhotoPickerPresenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        window.rootViewController = UIHostingController(rootView: Parent(count: count, presenter: presenter))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await settle()
        let before = count.owner
        XCTAssertGreaterThan(before, 0)
        presenter.open()
        try await settle()
        XCTAssertEqual(count.owner, before)
    }

    func testOpeningTwiceNotifiesOnce() {
        let presenter = PhotoPickerPresenter()
        presenter.open()
        let changed = expectation(description: "changed")
        changed.isInverted = true
        withObservationTracking { _ = presenter.isPresented } onChange: { changed.fulfill() }
        presenter.open()
        wait(for: [changed], timeout: 0.1)
        XCTAssertTrue(presenter.isPresented)
    }

    func testPasteIsAskedOnlyOnRefreshAndChangesOnlyWithTheAnswer() {
        let clipboard = Clipboard()
        var asked = 0
        let paste = PasteAvailability { asked += 1; return clipboard.holdsSomething }
        XCTAssertFalse(paste.available)
        XCTAssertFalse(paste.available)
        XCTAssertEqual(asked, 0)

        let notified = Notified()
        func track() { withObservationTracking { _ = paste.available } onChange: { notified.count += 1 } }
        track()
        paste.refresh()
        XCTAssertEqual(notified.count, 0)
        clipboard.holdsSomething = true
        paste.refresh()
        XCTAssertTrue(paste.available)
        XCTAssertEqual(notified.count, 1)
        track()
        paste.refresh()
        XCTAssertEqual(notified.count, 1)
        XCTAssertEqual(asked, 3)
    }

    private struct PasteOwner: View {
        let paste: PasteAvailability
        var body: some View { Text("box").tracksPaste(paste) }
    }

    func testPasteIsAskedOnAppearOnBecomingActiveAndOnAClipboardChange() async throws {
        var asked = 0
        let paste = PasteAvailability { asked += 1; return false }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        window.rootViewController = UIHostingController(rootView: PasteOwner(paste: paste))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await settle()
        XCTAssertGreaterThan(asked, 0)
        for name in [UIApplication.didBecomeActiveNotification, UIPasteboard.changedNotification] {
            let before = asked
            NotificationCenter.default.post(name: name, object: nil)
            try await settle()
            XCTAssertEqual(asked, before + 1, name.rawValue)
        }
    }
}
