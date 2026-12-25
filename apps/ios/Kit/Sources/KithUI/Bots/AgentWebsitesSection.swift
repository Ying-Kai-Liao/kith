import KithKit
import SwiftUI

/// Websites, under an agent's People: the sites everyone it is shared with may connect to. The ledger's `*` domain
/// rows; the ones its package declares can't be removed here.
struct AgentWebsitesSection: View {
    let store: AccessStore
    @Environment(BotStore.self) private var model
    @State private var adding = false

    private var name: String { model.agentBot(store.agent)?.name ?? store.agent }

    var body: some View {
        switch store.ledger {
        case .hidden: EmptyView()
        case .loading: CardSection(Websites.title) { SheetNote(text: "Loading…") }
        // The host's own words are under People, read from the same call.
        case .failed: CardSection(Websites.title) { SheetNote(text: "Couldn't read the websites.", danger: true) }
        case .loaded(let grants):
            if AccessTab.showsWebsites(grants, people: store.people) { section(AccessTab.websites(grants)) }
        }
    }

    private func section(_ sites: [AccessGrant]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            CardSection(Websites.title, footer: sites.isEmpty ? nil : Websites.footer(name)) {
                if sites.isEmpty { SheetNote(text: Websites.empty(name)) }
                ForEach(sites) { site in
                    SheetRow(icon: "globe", title: site.target,
                             detail: site.isFromPackage ? Websites.comesWith(name) : Websites.addedByYou) {
                        if !site.isFromPackage { remove(site) }
                    }
                }
                if store.canAddSite {
                    Button { adding = true } label: { SheetRow(icon: "plus", title: Websites.addRow, chevron: true) }
                        .buttonStyle(.plain)
                        .disabled(model.isOffline)
                        .opacity(model.isOffline ? 0.4 : 1)
                }
            }
            if let error = store.siteError {
                Text(error).font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .kithSheet(isPresented: $adding) { AddWebsiteSheet(store: store) }
    }

    @ViewBuilder private func remove(_ site: AccessGrant) -> some View {
        if store.removing.contains("grant/" + site.key) {
            ProgressView().controlSize(.small)
        } else {
            IconButton("Remove", systemImage: "trash") { Task { await store.remove(site) } }
                .disabled(model.isOffline)
                .opacity(model.isOffline ? 0.4 : 1)
        }
    }
}

/// "Add a website": one field for a host or a pasted link.
struct AddWebsiteSheet: View {
    let store: AccessStore
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var text = ""
    @State private var error: String?
    /// Set as the button is tapped, before the call starts, so a second tap does nothing.
    @State private var sending = false

    private var blank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(Websites.addRow)
            VStack(alignment: .leading, spacing: 12) {
                TextField(Websites.placeholder, text: $text)
                    .keyboardType(.URL)
                    .plainTextInput()
                    .submitLabel(.done)
                    .onSubmit(add)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 44)
                    .background(Palette.panel, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                Text(Websites.note).font(.footnote).foregroundStyle(Palette.muted)
                if let error {
                    Text(error).font(.footnote).foregroundStyle(Palette.danger)
                }
                Button(action: add) {
                    Text(Websites.addButton(text)).lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity)
                }
                .buttonStyle(.primary)
                .disabled(blank || sending || model.isOffline)
            }
            .padding(.horizontal, 16)
            Spacer(minLength: 0)
        }
        .background(Palette.background)
        .onChange(of: text) { error = nil }
    }

    private func add() {
        // The keyboard's Done reaches here too, past the button's own disabled state.
        guard !blank, !sending, !model.isOffline else { return }
        guard let host = Websites.host(in: text) else { error = Websites.notAnAddress; return }
        if case .loaded(let grants) = store.ledger, Websites.isListed(host, in: grants) {
            error = Websites.listed(host)
            return
        }
        sending = true
        Task {
            defer { sending = false }
            if let problem = await store.addSite(host) { error = problem } else { dismiss() }
        }
    }
}
