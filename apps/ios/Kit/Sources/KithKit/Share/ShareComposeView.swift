import SwiftUI

/// The share sheet's one screen: what is being shared, a note, and the chat it goes to. Opened from a suggestion in the
/// share sheet the chat is already chosen (`preselected`) and the note takes focus; opened from the Kith icon the list
/// of chats comes after the preview. Used by the share extension (ShareExtension/ShareComposer.swift) and the demo shots.
public struct ShareComposeView: View {
    let content: ShareContent
    /// Chats that can be sent to, most recent first.
    let chats: [BotSnapshot]
    let accountId: String?
    /// The name of each Mac; shown with a chat only when the account has two or more.
    let macNames: [ComputerID: String]
    let lastTarget: BotReference?
    /// The chat picked in the share sheet's suggestions, when it is one of `chats`.
    let preselected: BotReference?
    let queue: (PendingShare) -> Void
    let finish: () -> Void
    let cancel: () -> Void

    @State private var note = ""
    @State private var selected: BotReference?
    @State private var sent = false
    @State private var path: [Step] = []
    @FocusState private var noteFocused: Bool

    private enum Step: Hashable { case change }

    public init(content: ShareContent, chats: [BotSnapshot], accountId: String?, macNames: [ComputerID: String],
                lastTarget: BotReference?, preselected: BotReference?, queue: @escaping (PendingShare) -> Void,
                finish: @escaping () -> Void, cancel: @escaping () -> Void) {
        self.content = content
        // Ties on lastAt fall back to the name, so the list does not reshuffle between opens (dictionary order).
        self.chats = chats.sorted { ($0.bot.lastAt, $1.bot.name) > ($1.bot.lastAt, $0.bot.name) }
        self.accountId = accountId
        self.macNames = macNames
        self.lastTarget = lastTarget
        self.preselected = preselected.flatMap { ref in
            chats.contains { BotReference(accountId: accountId, computerId: $0.computerId, botId: $0.bot.id) == ref } ? ref : nil
        }
        self.queue = queue
        self.finish = finish
        self.cancel = cancel
    }

    private func reference(_ chat: BotSnapshot) -> BotReference {
        BotReference(accountId: accountId, computerId: chat.computerId, botId: chat.bot.id)
    }

    private var chosen: BotSnapshot? { chats.first { reference($0) == selected } }
    private var showsMacs: Bool { macNames.count >= 2 }

    public var body: some View {
        NavigationStack(path: $path) {
            Group {
                if !content.loading && content.isEmpty {
                    ContentUnavailableView("Nothing to send", systemImage: "link",
                                           description: Text("Kith takes links, text, photos and videos."))
                } else if chats.isEmpty {
                    ContentUnavailableView("No chats yet", systemImage: "bubble.left",
                                           description: Text("Open Kith and connect a computer first."))
                } else {
                    form
                }
            }
            .navigationTitle("Send to Kith")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel) }
                ToolbarItem(placement: .confirmationAction) {
                    if content.loading {
                        ProgressView()
                    } else {
                        Button("Send", action: send).fontWeight(.semibold).tint(Palette.ink)
                            .disabled(selected == nil || !content.canSend || sent)
                    }
                }
            }
            .navigationDestination(for: Step.self) { _ in
                List { sendTo }
                    .navigationTitle("Send to")
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
        .task {
            if selected == nil {
                selected = preselected ?? chats.map(reference).first { $0 == lastTarget } ?? chats.first.map(reference)
            }
            if preselected != nil {
                // The list has to be up before the keyboard can take its field.
                try? await Task.sleep(for: .milliseconds(350))
                noteFocused = true
            }
        }
    }

    private var form: some View {
        List {
            if preselected != nil, let chat = chosen {
                Section("To") {
                    NavigationLink(value: Step.change) {
                        HStack(spacing: 12) {
                            face(chat)
                            names(chat, style: .body)
                            Spacer(minLength: 8)
                            Text("Change").foregroundStyle(.secondary)
                        }
                    }
                }
            }
            Section {
                ShareContentPreview(content: content, compact: noteFocused)
                TextField("Add a note", text: $note, axis: .vertical).lineLimit(1...4).focused($noteFocused)
                    .tint(Palette.ink)
            } footer: {
                Text("Sends when Kith next opens.").font(.system(size: 13))
            }
            if preselected == nil { sendTo }
        }
    }

    private var sendTo: some View {
        Section("Send to") {
            ForEach(chats, id: \.self) { chat in
                Button {
                    selected = reference(chat)
                    path = []
                } label: {
                    HStack(spacing: 12) {
                        face(chat)
                        names(chat, style: .body)
                        Spacer(minLength: 8)
                        Image(systemName: selected == reference(chat) ? "checkmark.circle.fill" : "circle")
                            .font(.title3)
                            .foregroundStyle(selected == reference(chat) ? Palette.ink : Palette.faint)
                    }
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func face(_ chat: BotSnapshot) -> some View {
        Group {
            if chat.bot.isGroup {
                GroupAvatar(members: [], size: 32, still: true, id: chat.bot.id)
            } else {
                CharacterAvatar(bot: chat.bot, size: 32, still: true)
            }
        }
        .frame(width: 32, height: 32)
    }

    private func names(_ chat: BotSnapshot, style: Font) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(chat.bot.name).font(style).foregroundStyle(.primary)
            if showsMacs, let mac = macNames[chat.computerId] {
                Text(mac).font(.footnote).foregroundStyle(.secondary)
            }
        }
    }

    private func send() {
        guard !sent, let selected, content.canSend else { return }
        sent = true
        let text = SharedLink.message(link: content.link, title: content.title, text: content.text, note: note)
        queue(PendingShare(id: content.shareId, target: selected, text: text, files: content.media.compactMap(\.file)))
        finish()
    }
}

/// What is being shared: a link's title and domain, or the text, and the photos and videos as tiles.
struct ShareContentPreview: View {
    let content: ShareContent
    /// The keyboard is up: a lone picture shrinks so the note and the footer stay above it.
    var compact = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let link = content.link {
                linkBlock(link)
            } else if let text = content.text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text(text).font(.subheadline).foregroundStyle(.secondary).lineLimit(3)
            }
            if !content.media.isEmpty { media }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func linkBlock(_ link: URL) -> some View {
        if let title = content.title, !title.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline).lineLimit(2)
                Text(ShareSummary.domain(link)).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
            }
        } else {
            Text(ShareSummary.domain(link, withPath: true)).font(.headline).lineLimit(1)
        }
    }

    private var media: some View {
        VStack(alignment: .leading, spacing: 8) {
            if content.media.count == 1, let only = content.media.first {
                ShareTile(media: only, size: nil, more: 0, maxHeight: compact ? 90 : 180)
            } else {
                HStack(spacing: 6) {
                    ForEach(Array(content.media.prefix(4).enumerated()), id: \.element.id) { index, item in
                        ShareTile(media: item, size: 72, more: index == 3 && content.media.count > 4 ? content.media.count - 3 : 0)
                    }
                }
            }
            Text(ShareSummary.countLine(content.media)).font(.system(size: 13)).foregroundStyle(.secondary)
            if content.hasTooLarge {
                Text(ShareLimits.tooLarge).font(.system(size: 13)).foregroundStyle(Palette.negative)
            }
        }
    }
}

/// One photo or video: a square when `size` is given, else the picture fitted to the row (up to 180 pt tall).
struct ShareTile: View {
    let media: ShareMedia
    let size: CGFloat?
    /// More than 0: how many the tile stands for; it shows "+N" over a scrim.
    let more: Int
    var maxHeight: CGFloat = 180

    var body: some View {
        Group {
            if let size {
                picture(fill: true).frame(width: size, height: size)
            } else {
                picture(fill: false).frame(maxHeight: maxHeight)
            }
        }
        // The panel only shows behind a placeholder or a square; a fitted picture has no band around it.
        .background(media.thumbnail == nil || size != nil ? Palette.panel : Color.clear)
        .overlay { if media.isTooLarge { tooLargeMark } }
        .overlay(alignment: .bottomLeading) { if media.kind == .video, more == 0 { videoMark } }
        .overlay {
            if more > 0 {
                ZStack {
                    Color.black.opacity(0.5)
                    Text("+\(more)").font(.system(size: 20, weight: .semibold)).foregroundStyle(.white)
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .accessibilityLabel(media.kind == .video ? "Video" : "Photo")
    }

    @ViewBuilder
    private func picture(fill: Bool) -> some View {
        if let image = media.thumbnail {
            if fill {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                Image(uiImage: image).resizable().scaledToFit()
            }
        } else {
            Image(systemName: media.kind == .video ? "video" : "photo")
                .font(.title3).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .frame(minHeight: size == nil ? 96 : 0)
        }
    }

    /// Dims a file that is over the limit, so the list of tiles shows which one blocks Send.
    private var tooLargeMark: some View {
        ZStack(alignment: .topTrailing) {
            Color.black.opacity(0.45)
            Image(systemName: "exclamationmark.circle.fill")
                .font(.system(size: 16)).foregroundStyle(.white).padding(5)
        }
    }

    private var videoMark: some View {
        HStack(spacing: 3) {
            Image(systemName: "play.fill").font(.system(size: 9))
            if let duration = media.duration { Text(ShareSummary.duration(duration)).font(.system(size: 11, weight: .medium)).monospacedDigit() }
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 6).padding(.bottom, 4).padding(.top, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(LinearGradient(colors: [.clear, .black.opacity(0.45)], startPoint: .top, endPoint: .bottom))
    }
}
