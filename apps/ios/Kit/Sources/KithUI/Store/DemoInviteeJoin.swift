#if DEBUG
import KithKit
import Foundation

/// The `invitee-invite`, `invitee-wait`, `invitee-used*` and `invitee-signin-error` demos: Jasmine's invite screen from Kai (designer onboard_gen.py `inv`) and the
/// "Almost in" wait box (`wait`), over made-up data.
extension DemoScreens {
    /// Named as Crew names them, so the faces are the crew portraits.
    public static let inviteeDemoItems = [
        InvitePreviewItem(kind: .agent, id: "designer", name: "Designer", suitableFor: "Designs screens and pages", level: .work),
        InvitePreviewItem(kind: .agent, id: "product-lead", name: "Product lead", suitableFor: "Keeps the product plan and backlog", level: .ask),
        InvitePreviewItem(kind: .room, id: "demo", name: "5 Dec demo", suitableFor: "Designer and Product lead", level: nil),
    ]

    private struct DemoInvitePreview: InvitePreviewProvider {
        var used = false

        func preview(for link: InviteLink) async throws -> InvitePreview {
            let preview = InvitePreview(
                inviterName: "Kai", computerName: "Kai's Mac mini", note: "Here are the two you'll want, and the group we use for the demo.",
                items: DemoScreens.inviteeDemoItems)
            if used { throw UsedInvite(preview: preview) }
            return preview
        }
    }

    /// The invite screen's model, loading the made-up preview.
    @MainActor
    public static func inviteePreviewModel(used: Bool = false) -> InvitePreviewModel {
        InvitePreviewModel(link: InviteLink(computerId: "demo", inviteId: "demo", token: String(repeating: "a", count: 43)), provider: DemoInvitePreview(used: used))
    }
}
#endif
