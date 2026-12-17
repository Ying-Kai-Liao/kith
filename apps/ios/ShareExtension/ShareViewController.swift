import Intents
import KithKit
import SwiftUI
import UIKit

/// "Kith" in another app's share sheet: pick a chat, add a note, and the link, text, photos and videos are queued in the
/// App Group. The app sends them when it next opens (KithApp.deliverShares); this process has no connection to the
/// computer. Opened from a chat in the share sheet's suggestions, that chat is already chosen.
final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        let items = (extensionContext?.inputItems as? [NSExtensionItem]) ?? []
        let context = SharedStore.activeContext
        // The suggestion row hands over the conversation the app donated (`conversationIdentifier` is "<computer>/<bot>").
        let intent = extensionContext?.intent as? INSendMessageIntent
        let content = ShareContent()
        let composer = ShareComposer(
            content: content,
            context: context,
            preselected: BotReference(conversationIdentifier: intent?.conversationIdentifier, accountId: context.accountID),
            finish: { [weak self] in self?.extensionContext?.completeRequest(returningItems: nil) },
            cancel: { [weak self] in
                self?.extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
            }
        )
        let host = UIHostingController(rootView: composer)
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
        Task { @MainActor in await content.load(from: items) }
    }
}
