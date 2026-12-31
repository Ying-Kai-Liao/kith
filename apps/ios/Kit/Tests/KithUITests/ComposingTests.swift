import SwiftUI
import Testing
import UIKit
@testable import KithUI

// A name tapped while an input method is composing: what the composer does (commit, then replace), on the text view a
// SwiftUI field really uses.

@MainActor @Observable private final class Box { var draft = "" }

private struct Field: View {
    @Bindable var box: Box
    var body: some View { TextField("Message", text: $box.draft, axis: .vertical) }
}

@MainActor private func textView(in view: UIView) -> UITextView? {
    (view as? UITextView) ?? view.subviews.lazy.compactMap { textView(in: $0) }.first
}

@MainActor private func settle() async { try? await Task.sleep(for: .milliseconds(200)) }

@MainActor @Test func aNamePickedWhileComposingLeavesNoPinyinAndNoSecondCopy() async throws {
    let box = Box()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    window.rootViewController = UIHostingController(rootView: Field(box: box))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    await settle()
    let field = try #require(textView(in: window))
    field.becomeFirstResponder()
    field.insertText("@")
    field.setMarkedText("shu yu", selectedRange: NSRange(location: 6, length: 0))
    #expect(field.markedTextRange != nil)
    await settle()

    // No wait between the commit and the change: that is what a tap on a name does.
    Composing.commit({ field.unmarkText() }, show: { Composing.show($0, in: field) }) {
        box.draft = "@林書瑜 "
        return box.draft
    }
    await settle()
    #expect(field.markedTextRange == nil)
    #expect(field.text == "@林書瑜 ")
    #expect(box.draft == "@林書瑜 ")
}
