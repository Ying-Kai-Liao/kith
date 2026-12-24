import KithKit
import Foundation
import Observation

/// The invite sheet's first step: loads what the invite is for. A failed load is not an error the person sees;
/// `generic` is shown instead and joining goes on.
@MainActor
@Observable
public final class InvitePreviewModel {
    public enum Phase: Equatable, Sendable {
        case loading
        case loaded(InvitePreview)
        /// The provider failed: a generic line, same Accept.
        case generic
        /// The invite can't be used (expired, used, cancelled, invalid), or the cloud couldn't be reached
        /// (`.network`, which `load()` tries again).
        case problem(InvitePreviewProblem)
    }

    public let link: InviteLink
    public private(set) var phase: Phase = .loading
    @ObservationIgnored private let provider: any InvitePreviewProvider
    @ObservationIgnored private var loading = false
    /// What a used invite was for, when the cloud still sends it.
    private var usedPreview: InvitePreview?

    public init(link: InviteLink, provider: any InvitePreviewProvider = CloudInvitePreviewProvider(baseURL: nil)) {
        self.link = link
        self.provider = provider
    }

    /// The loaded preview, or a used invite's, if any.
    public var preview: InvitePreview? {
        if case .loaded(let p) = phase { return p }
        return usedPreview
    }

    /// Whether this phase may join. A used invite may: it can be this person's own earlier join, and the cloud lets the
    /// same account in again and refuses any other. The other problems are final.
    public var mayJoin: Bool {
        switch phase {
        case .loading, .loaded, .generic, .problem(.used): true
        case .problem: false
        }
    }

    /// The join's message when the cloud refused a used invite: this account is not the one that used it.
    nonisolated public static func refusedAsUsed(_ message: String?) -> Bool {
        message == "This invite was already used"
    }

    /// Loads once; asking again while it runs or after it finished does nothing.
    public func load() async {
        guard phase == .loading || phase == .problem(.network), !loading else { return }
        loading = true
        defer { loading = false }
        do {
            phase = .loaded(try await provider.preview(for: link))
        } catch let used as UsedInvite {
            usedPreview = used.preview
            phase = .problem(.used)
        } catch let problem as InvitePreviewProblem {
            phase = .problem(problem)
        } catch {
            phase = .generic
        }
    }

    /// The bot the done step opens: one whose id or name matches the first preview item that has a match in `bots`.
    /// Nil when none does (the preview's ids are not guaranteed to be real bots), then the bot list opens instead.
    nonisolated public static func target(for items: [InvitePreviewItem], in bots: [Bot]) -> Bot? {
        for item in items {
            if let bot = bots.first(where: { $0.id == item.id })
                ?? bots.first(where: { $0.name.caseInsensitiveCompare(item.name) == .orderedSame }) {
                return bot
            }
        }
        return nil
    }
}
