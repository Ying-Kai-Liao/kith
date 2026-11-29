import KithKit
import SwiftUI

/// A chat with one person, for the one who invited them and for the invited person (spec §3). The header opens the
/// person page (or the contact sheet); the footer is the composer while the contact is live and a bar once it is over.
public struct PersonChatView: View {
    let store: PersonChatStore
    let contactId: String
    /// Tap on the face or name: Kai's person page, Jasmine's contact sheet.
    let openPage: () -> Void
    let back: () -> Void
    /// The header's second line while the contact is live ("Uses architect, coder"); nil shows none.
    var subline: String?
    var focusComposer = false
    @FocusState private var focused: Bool
    @State private var draft = ""
    @State private var failed: PersonChatItem?
    @State private var confirmUndo = false
    @State private var confirmDelete = false

    public init(store: PersonChatStore, contactId: String, subline: String? = nil, focusComposer: Bool = false,
                openPage: @escaping () -> Void, back: @escaping () -> Void) {
        self.store = store
        self.contactId = contactId
        self.subline = subline
        self.focusComposer = focusComposer
        self.openPage = openPage
        self.back = back
    }

    private var contact: Contact? { store.contact(contactId) }
    private var name: String { contact.map(PersonChatNames.display) ?? "" }
    private var items: [PersonChatItem] { store.items(contactId) }
    private var iAmInviter: Bool { contact?.role == .inviter }

    public var body: some View {
        VStack(spacing: 0) {
            header
            thread
            footer
        }
        .background(Palette.background)
        .hidesSystemNavigationBar()
        .task {
            draft = store.draft(contactId)
            store.markRead(contactId)
            if focusComposer { focused = true }
        }
        .onChange(of: items.count) { _, _ in store.markRead(contactId) }
        .onChange(of: draft) { _, text in store.setDraft(text, for: contactId) }
        .confirmationDialog("", isPresented: Binding(get: { failed != nil }, set: { if !$0 { failed = nil } }), titleVisibility: .hidden) {
            if let item = failed {
                if item.delivery == .failed {
                    Button("Try Again") { Task { await store.retry(item.id, in: contactId) } }
                }
                Button("Delete", role: .destructive) { store.delete(item.id, in: contactId) }
            }
        }
        .kithDialog("Add \(name) back?", isPresented: $confirmUndo,
                    message: "\(name) gets back the agents and rooms they had, and you can message each other again.") {
            [DialogAction("Add Back") { Task { _ = await store.undo(contactId) } }]
        }
        .kithDialog("Delete this chat?", isPresented: $confirmDelete,
                    message: "It's removed from this \(Self.deviceWord). \(name)'s copy stays with \(name).") {
            [DialogAction("Delete", destructive: true) { store.deleteChat(contactId); back() }]
        }
    }

    private static var deviceWord: String {
        #if canImport(UIKit)
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #else
        "device"
        #endif
    }

    // MARK: header

    private var header: some View {
        ScreenHeader {
            BackButton(action: back)
        } title: {
            Button(action: openPage) {
                HStack(spacing: 8) {
                    PersonFace(name: name, id: contactId, size: 30, faded: contact?.live == false)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(name).kithText(.topBar).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
                        if let line = headerLine {
                            Text(line).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
                        }
                    }
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("\(name), open page"))
        } trailing: {
            Color.clear.frame(width: 44, height: 44)
        }
    }

    /// Jasmine's header has no second line; Kai's names what is shared, or says Removed.
    private var headerLine: String? {
        guard iAmInviter, let contact else { return nil }
        if !contact.live { return "Removed" }
        if contact.paused == true { return "Paused · can still message you" }
        return subline
    }

    // MARK: thread

    private var thread: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 0) {
                    if items.isEmpty {
                        empty
                    }
                    ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                        let previous = index > 0 ? items[index - 1] : nil
                        let next = index + 1 < items.count ? items[index + 1] : nil
                        if previous == nil || PersonChatTime.dayLabel(for: previous?.at ?? 0) != PersonChatTime.dayLabel(for: item.at) {
                            Text(PersonChatTime.dayLabel(for: item.at)).kithText(.secondary).foregroundStyle(Palette.muted)
                                .padding(.vertical, 10)
                        }
                        row(item, previous: previous, next: next)
                            .id(item.id)
                    }
                    Color.clear.frame(height: 8).id("end")
                }
                .padding(.horizontal, KithSpacing.gutter)
            }
            .defaultScrollAnchor(.bottom)
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: items.last?.id) { _, _ in withAnimation { proxy.scrollTo("end", anchor: .bottom) } }
        }
    }

    private var empty: some View {
        VStack(spacing: 8) {
            PersonFace(name: name, id: contactId, size: 64)
            Text("You and \(name) haven't talked in Kith yet").kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                .multilineTextAlignment(.center)
            Text("Messages here are encrypted end to end. The cloud passes them on but can't read them.")
                .kithText(.secondary).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
        }
        .padding(.top, 60).padding(.horizontal, 24)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder private func row(_ item: PersonChatItem, previous: PersonChatItem?, next: PersonChatItem?) -> some View {
        let sameRunAsPrevious = previous.map { $0.kind == item.kind && item.at - $0.at < 120_000 } ?? false
        let endsRun = !(next.map { $0.kind == item.kind && $0.at - item.at < 120_000 } ?? false)
        switch item.kind {
        case .mine, .theirs:
            bubble(item, endsRun: endsRun).padding(.top, previous == nil ? 0 : sameRunAsPrevious ? 2 : 10)
        case .unreadable:
            systemLine("A message couldn't be read")
        case .removedByMe: systemLine("You removed \(name)")
        case .removedByThem: systemLine("\(name) removed you")
        case .addedBackByMe: systemLine("You added \(name) back")
        case .addedBackByThem: systemLine("\(name) added you back")
        case .newDevice:
            Button(action: openPage) {
                systemLine(item.computer ? "\(name) added a computer" : "\(name) added a new device: \(item.text)")
            }
            .buttonStyle(.plain)
        }
    }

    private func systemLine(_ text: String) -> some View {
        Text(text).kithText(.secondary).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
            .frame(maxWidth: .infinity).padding(.horizontal, 24).padding(.vertical, 12)
    }

    private func bubble(_ item: PersonChatItem, endsRun: Bool) -> some View {
        let mine = item.kind == .mine
        let caption = PersonChatCaption.of(item, in: items)
        let broken = caption == .notSentRetry || caption == .notSentRemoved
        return VStack(alignment: mine ? .trailing : .leading, spacing: 3) {
            HStack(alignment: .bottom, spacing: 6) {
                if mine {
                    Spacer(minLength: 48)
                    if broken { Image(systemName: "exclamationmark.circle.fill").font(.system(size: 20)).foregroundStyle(Palette.danger) }
                } else {
                    // Their face at the bottom of each run of their bubbles; yours never shows.
                    if endsRun { PersonFace(name: name, id: contactId, size: 28) } else { Color.clear.frame(width: 28, height: 28) }
                }
                Text(item.text)
                    .kithText(.body)
                    .foregroundStyle(Palette.ink)
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(mine ? Palette.bubbleUser : Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    .opacity(item.delivery == .sending || item.delivery == .waiting ? 0.55 : 1)
                    .contextMenu {
                        Section("\(mine ? "Sent" : "Received") \(PersonChatTime.dayLabel(for: item.at)) · \(PersonChatTime.rowLabel(for: item.at))") {
                            Button("Copy", systemImage: "square.on.square") { Pasteboard.copy(item.text) }
                        }
                    }
                    .onTapGesture { if broken { failed = item } }
                    .accessibilityHint(broken ? "Not sent. Double tap to try again." : "")
                if !mine { Spacer(minLength: 48) }
            }
            if let caption {
                captionText(caption).onTapGesture { if broken { failed = item } }
            }
        }
        .frame(maxWidth: .infinity, alignment: mine ? .trailing : .leading)
    }

    @ViewBuilder private func captionText(_ caption: PersonChatCaption) -> some View {
        switch caption {
        case .sending: Text("Sending…").kithText(.secondary).foregroundStyle(Palette.muted)
        case .waiting: Text("Waiting for a connection").kithText(.secondary).foregroundStyle(Palette.muted)
        case .sent: Text("Sent").kithText(.secondary).foregroundStyle(Palette.muted)
        case .notSentRetry: Text("Not sent · Retry").kithText(.secondary).foregroundStyle(Palette.danger)
        case .notSentRemoved:
            Text(iAmInviter ? "Not sent · \(name) was removed" : "Not sent · \(name) removed you")
                .kithText(.secondary).foregroundStyle(Palette.danger)
        }
    }

    // MARK: footer

    @ViewBuilder private var footer: some View {
        if let contact {
            switch PersonChatFooter.of(contact) {
            case .composer:
                PersonChatComposer(text: $draft, placeholder: "Message \(name)", focus: $focused) {
                    let text = draft
                    draft = ""
                    Task { await store.send(text, to: contactId) }
                }
                .padding(.vertical, 6)
            case .undoBar:
                PersonChatEndedBar(text: "\(name) can't message you.", button: "Undo") { confirmUndo = true }
            case .readOnlyBar:
                PersonChatEndedBar(text: "You can still read this chat, but you can't reply.", button: "Delete") { confirmDelete = true }
            case .unavailable:
                EmptyView()
            }
            if let error = store.error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger).padding(.horizontal, KithSpacing.gutter).padding(.bottom, 6)
            }
        }
    }
}
