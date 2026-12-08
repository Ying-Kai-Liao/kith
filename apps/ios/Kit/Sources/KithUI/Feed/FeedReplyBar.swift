import KithKit
import SwiftUI

/// The inline reply under a card: goes to the post's chat and thread. @ chips name the group's agents only;
/// a removed chat has no box.
struct FeedReplyBar: View {
    let post: HostContract.Post
    let feed: FeedStore
    /// The page reader shows the same bar without these: it says "Sent" and Open is left out.
    var agentName: String?
    var onOpenChat: ((_ chat: String, _ entry: String?) -> Void)?
    let onClose: () -> Void
    @State private var text = ""
    @State private var sent = false
    @FocusState private var focused: Bool

    var body: some View {
        if feed.isChatRemoved(post) {
            Text("chat removed").font(KithText.secondary.font).foregroundStyle(Palette.muted)
        } else if sent {
            // The send does not return the entry id, so Open lands on the chat's end (the sent message is the newest).
            HStack(spacing: 8) {
                Image(systemName: "bubble.left").foregroundStyle(Palette.muted)
                Text(agentName.map { "Sent to \($0)" } ?? "Sent").foregroundStyle(Palette.muted)
                Spacer(minLength: 0)
                if let onOpenChat { Button("Open ›") { onOpenChat(post.source.chat, nil) }.foregroundStyle(Palette.ink) }
            }
            .font(KithText.secondary.font)
            .task {
                try? await Task.sleep(for: .seconds(4))
                if !Task.isCancelled { withAnimation(Motion.layout) { onClose() } }
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                let members = feed.mentionable(in: post)
                if !members.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(members) { bot in
                                Button { text += (text.isEmpty || text.hasSuffix(" ") ? "" : " ") + "@\(bot.name) " } label: {
                                    HStack(spacing: 5) {
                                        FeedFace(bot: bot, agent: bot.name, size: 18)
                                        Text("@\(bot.name)").font(KithText.label.font).foregroundStyle(Palette.ink)
                                    }
                                    .padding(.leading, 6).padding(.trailing, 10).padding(.vertical, 4)
                                    .background(Palette.bubbleAgent, in: Capsule())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
                HStack(alignment: .bottom, spacing: 8) {
                    TextField("Reply", text: $text, axis: .vertical)
                        .lineLimit(1...4)
                        .font(KithText.body.font)
                        .focused($focused)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background(Palette.background, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    Button {
                        Task {
                            let body = ReplyQuote.compose(quote: Self.quote(post.title), text: text)
                            if await feed.reply(to: post, text: body) { text = ""; sent = true }
                        }
                    } label: {
                        Image(systemName: "arrow.up.circle.fill").font(.system(size: 30))
                            .symbolRenderingMode(.palette)
                            .foregroundStyle(Palette.background, canSend ? Palette.ink : Palette.faint)
                    }
                    .disabled(!canSend)
                    .accessibilityLabel("Send reply")
                }
            }
            .onAppear { focused = true }
        }
    }

    /// The post's title as the reply-ui quote line: first non-empty line, same cut as a quoted message.
    static func quote(_ title: String) -> String? {
        let first = title.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.first { !$0.isEmpty }
        guard let first else { return nil }
        return first.count > ReplyQuote.maxLength ? String(first.prefix(ReplyQuote.maxLength)) + "…" : first
    }

    private var canSend: Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !feed.replying.contains(post.id)
    }
}
