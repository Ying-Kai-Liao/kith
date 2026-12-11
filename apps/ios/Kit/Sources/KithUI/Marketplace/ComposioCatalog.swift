import Foundation
import KithKit
import Observation

/// The Composio apps the Extensions screens browse: the key's state, one search's apps and the cursor for the
/// next page, plus the one sheet the rows open (connect, give, manage, key). Shared by the "Apps" section of the
/// catalogue search and the Apps page, so both rows open the same things.
@MainActor @Observable
final class ComposioCatalog {
    enum Sheet: Identifiable {
        case key
        /// `pick`: a fresh connect ends in "Who can use it?"; a Sign in again just closes.
        case connect(ComposioApp, pick: Bool)
        case give(ComposioApp)
        case manage(ComposioApp)

        var id: String {
            switch self {
            case .key: "key"
            case .connect(let app, _): "connect-" + app.slug
            case .give(let app): "give-" + app.slug
            case .manage(let app): "manage-" + app.slug
            }
        }
    }

    private(set) var status: ComposioStatus?
    private(set) var page = ComposioAppsPage()
    private(set) var loading = true
    private(set) var loadingMore = false
    private(set) var error: String?
    /// The search the apps on screen answer; "Load more" continues that one.
    private(set) var query = ""
    var sheet: Sheet?
    /// The app whose page is pushed over the list that opened it.
    var managing: ComposioApp?
    private var request = UUID()

    var configured: Bool { status?.configured == true }

    func load(search: String, _ model: BotStore) async {
        let id = UUID()
        request = id
        query = search
        loading = true
        loadingMore = false
        defer { if request == id { loading = false } }
        #if DEBUG
        if ConnectorsDemo.on {
            status = ConnectorsDemo.composio
            page = ConnectorsDemo.composioPage(search: search, cursor: nil)
            return
        }
        #endif
        do {
            let client = try await model.ready()
            let s = try await client.composioStatus()
            let first = s.configured ? try await client.composioApps(search: search) : ComposioAppsPage()
            guard !Task.isCancelled, request == id else { return }
            status = s
            page = first
            error = nil
        } catch {
            guard !Task.isCancelled, request == id else { return }
            page = ComposioAppsPage()
            self.error = error.localizedDescription
        }
    }

    func loadMore(_ model: BotStore) async {
        guard let cursor = page.next, !loadingMore, !loading else { return }
        let id = request
        loadingMore = true
        defer { if request == id { loadingMore = false } }
        #if DEBUG
        if ConnectorsDemo.on {
            page.append(ConnectorsDemo.composioPage(search: query, cursor: cursor))
            return
        }
        #endif
        do {
            let more = try await model.ready().composioApps(search: query, cursor: cursor)
            guard !Task.isCancelled, request == id else { return }
            page.append(more)
            error = nil
        } catch {
            guard !Task.isCancelled, request == id else { return }
            self.error = error.localizedDescription
        }
    }

    /// The key was added or removed: take its state and read the apps again.
    func keyChanged(_ new: ComposioStatus, _ model: BotStore) async {
        status = new
        await load(search: query, model)
        await model.refreshPlugins()
    }
}
