import KithKit
import SwiftUI

/// A sheet the bot screens open: the invite form (with agents ticked, or a finished invite) or one bot's detail.
public struct BotSheetTarget: Identifiable {
    public enum Kind {
        case invite(preset: Set<String>, result: InviteBotSheet.Result?)
        case detail(BotGuest)
    }

    public let id = UUID()
    public let store: BotStore
    public let kind: Kind

    public init(store: BotStore, kind: Kind) {
        self.store = store
        self.kind = kind
    }

    public static func invite(on store: BotStore, preset: Set<String> = []) -> BotSheetTarget {
        BotSheetTarget(store: store, kind: .invite(preset: preset, result: nil))
    }

    /// A fresh invite for a bot already there (its first link is lost or used); the result shows at once. Nil when the
    /// host refused (the store's `error` says why).
    @MainActor public static func newLink(for bot: BotGuest, on store: BotStore) async -> BotSheetTarget? {
        guard let made = await store.botGuests.createInvite(name: nil, provider: nil, agents: [], botId: bot.botId) else { return nil }
        let result = InviteBotSheet.Result(invite: made, name: bot.name, provider: bot.provider)
        return BotSheetTarget(store: store, kind: .invite(preset: [], result: result))
    }
}

public extension View {
    /// Presents `target` as a Kith sheet.
    func botSheets(_ target: Binding<BotSheetTarget?>, viewer: BotViewer) -> some View {
        kithSheet(item: target) { target in
            switch target.kind {
            case let .invite(preset, result):
                InviteBotSheet(store: target.store, preset: preset, result: result)
            case let .detail(bot):
                BotDetailView(bot: bot, viewer: viewer, store: target.store)
            }
        }
    }
}

/// One bot's page, pushed from the list.
private struct BotRoute: Hashable {
    let computerId: ComputerID
    let bot: BotGuest
}

/// An invited person's bots: the bots they invited, grouped by computer when they are a member of several. Pushed
/// from You (`root: false`, Back "You") or the root of a sheet (Close); a bot opens as a page pushed onto it.
public struct BotsView: View {
    let stores: [BotStore]
    let root: Bool
    /// `.owner` on the computer's owner (their Your bots page); `.invitee` for a person invited to the computer.
    let viewer: BotViewer
    @State private var target: BotSheetTarget?
    @State private var opened: BotRoute?

    public init(stores: [BotStore], root: Bool = true, viewer: BotViewer = .invitee) {
        self.stores = stores
        self.root = root
        self.viewer = viewer
    }

    /// The computer a new invite goes to: the first that has agents to offer.
    private var inviteStore: BotStore? { stores.first { !$0.botAgentChoices.isEmpty } }

    public var body: some View {
        if root {
            NavigationStack { page }
        } else {
            page
        }
    }

    private var page: some View {
        let any = stores.contains { !$0.botGuests.bots.isEmpty }
        return InnerPage("Your bots", root: root, back: "You",
                         create: inviteStore.map { store in (label: "Invite a bot", action: { target = .invite(on: store) }) }) {
            TileIcon(systemName: "bubbles.and.sparkles").frame(width: 36, height: 36)
        } context: {
            EmptyView()
        } content: {
            if !any {
                // The "+" is only drawn on a pushed page (a sheet root has Close there) and only with agents to offer.
                PageEmptyLine("No bots yet.", hint: !root && inviteStore != nil ? "Tap + to invite one." : nil)
            }
            ForEach(stores, id: \.computer.id) { store in
                BotsComputerSection(store: store, titled: stores.count > 1, viewer: viewer) { bot in
                    opened = BotRoute(computerId: store.computer.id, bot: bot)
                }
            }
        }
        .refreshable { for store in stores { await store.botGuests.refresh() } }
        .navigationDestination(item: $opened) { route in
            if let store = stores.first(where: { $0.computer.id == route.computerId }) {
                BotDetailView(bot: route.bot, viewer: viewer, store: store, root: false)
            }
        }
        .botSheets($target, viewer: viewer)
    }
}

private struct BotsComputerSection: View {
    let store: BotStore
    /// With several computers each group is named; with one the page title is enough.
    let titled: Bool
    let viewer: BotViewer
    let open: (BotGuest) -> Void

    private var guests: BotGuestStore { store.botGuests }

    var body: some View {
        let live = BotGuestStore.live(guests.bots)
        let ended = BotGuestStore.ended(guests.bots)
        if titled {
            PageSection(store.hostName) { liveRows(live) }
        } else if !live.isEmpty {
            liveRows(live)
        }
        if !ended.isEmpty {
            PageSection("Ended") {
                PageGrid {
                    ForEach(ended) { bot in BotGuestPageRow(bot: bot, viewer: viewer, store: store, open: open) }
                }
            }
        }
        // The owner's page has no footer (board v6); the cap on what the bots may ask is the one control under the rows.
        if viewer == .owner, !live.isEmpty { BotsCapRow(store: store) }
        if viewer == .invitee, !live.isEmpty || !ended.isEmpty {
            PageFooter("\(BotGuestRowModel.sentenceCase(store.ownerCalled)) can see what your bots ask, and may need to allow them first.") // pronoun-ok: about bots, agents or things
        }
        if let error = guests.error { PageErrorLine(error) }
    }

    private func liveRows(_ live: [BotGuest]) -> some View {
        PageGrid {
            ForEach(live) { bot in BotGuestPageRow(bot: bot, viewer: viewer, store: store, open: open) }
        }
    }
}
