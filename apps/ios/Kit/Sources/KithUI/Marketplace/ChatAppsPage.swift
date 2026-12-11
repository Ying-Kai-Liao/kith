import KithKit
import SwiftUI

/// Extensions › Chat apps: one code ties a Telegram, Discord or Slack account to your Kith person.
/// Takes the computer's `BotStore`, so a sharer's page can show it for a sharer's computer too.
public struct ChatAppsPage: View {
    let store: BotStore
    let back: String

    public init(store: BotStore, back: String = "Extensions") {
        self.store = store
        self.back = back
    }

    public var body: some View {
        InnerPage("Chat apps", back: back) {
            TileIcon(systemName: "bubble.left.and.bubble.right", size: 36)
        } context: {
            PageContextLine(store.hostName)
        } content: {
            LinkChatSection(store: store)
        }
    }
}

/// The body of the Chat apps page: the code card, then the one switch. The list of linked chat accounts is a gap:
/// the host has no read for it yet, so the page doesn't draw one. Hidden entirely when the host is older than
/// the `linkCode` method.
public struct LinkChatSection: View {
    let store: BotStore
    @State private var code: LinkCode?
    @State private var busy = false
    @State private var unsupported = false
    @State private var copied = false
    @State private var error: String?

    public init(store: BotStore) {
        self.store = store
    }

    public var body: some View {
        if unsupported {
            PageEmptyLine("Update Kith on \(store.hostName) to link a chat app.")
        } else {
            codeCard
            ScheduleMessagesToggle(store: store)
        }
    }

    /// 40 pt mono code, the instruction under it, then Copy (ink) and New code. Before the first code the card
    /// holds one button; a code past its time reads as expired until a new one is asked for.
    private var codeCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Your code").font(.footnote).foregroundStyle(Palette.secondary)
            if let code {
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    let left = code.expiry.timeIntervalSince(context.date)
                    VStack(alignment: .leading, spacing: 12) {
                        Text(code.code)
                            .font(.system(size: 40, weight: .semibold, design: .monospaced))
                            .foregroundStyle(left > 0 ? Palette.text : Palette.tertiary)
                            .textSelection(.enabled)
                        Text(left > 0
                             ? "Send /link \(code.code) to your Kith bot. Expires in \(max(1, Int((left / 60).rounded()))) min."
                             : "This code expired.")
                            .font(.subheadline)
                            .foregroundStyle(Palette.secondary)
                        buttons(code: code, expired: left <= 0)
                    }
                }
            } else {
                Text("Get a code, then send it to your Kith bot in Telegram, Discord or Slack.")
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
                HStack(spacing: 10) { pill("Get a code", prominent: true) { Task { await request() } } }
            }
            if let error { PageErrorLine(error) }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .task {
            #if DEBUG
            if DemoScreens.active, code == nil { code = LinkCode(code: "4829", expiresAt: Date.now.addingTimeInterval(9 * 60).timeIntervalSince1970 * 1000) }
            #endif
        }
    }

    private func buttons(code: LinkCode, expired: Bool) -> some View {
        HStack(spacing: 10) {
            if !expired {
                pill(copied ? "Copied" : "Copy", prominent: true) {
                    UIPasteboard.general.string = "/link \(code.code)"
                    copied = true
                }
            }
            pill("New code", prominent: expired) { Task { await request() } }
        }
    }

    private func pill(_ title: String, prominent: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.callout.weight(.semibold))
                .foregroundStyle(prominent ? Palette.background : Palette.text)
                .padding(.horizontal, 18)
                .padding(.vertical, 10)
                .background(prominent ? Palette.text : Palette.bubbleUser, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
        .disabled(busy)
    }

    private func request() async {
        guard !busy, let client = store.client else { return }
        busy = true
        error = nil
        copied = false
        defer { busy = false }
        do {
            code = try await client.linkCode()
        } catch let HostError.http(status, message) where status == 404 || message.localizedCaseInsensitiveContains("unknown method") {
            // An older host doesn't know the method: the card goes away rather than failing.
            unsupported = true
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// Whether a Schedule card's words also go to the person's Telegram or Discord chat with the agent; the card stays in
/// the app either way. Hidden until the host answers, so an older host never shows it.
public struct ScheduleMessagesToggle: View {
    let store: BotStore
    @State private var on: Bool?
    /// A change is with the host: taps meanwhile are ignored, so the switch can't flap.
    @State private var saving = false
    @State private var error: String?

    public init(store: BotStore) {
        self.store = store
    }

    public var body: some View {
        Group {
            if let on {
                VStack(alignment: .leading, spacing: 8) {
                    PageGrid {
                        SettingToggleRow("Tell me when a routine changes", icon: "clock",
                                         isOn: Binding(get: { on }, set: { next in Task { await set(next) } }))
                    }
                    if let error { PageErrorLine(error) }
                }
            } else {
                // An empty Group never runs its task: this keeps something for it to hang on.
                Color.clear.frame(height: 0)
            }
        }
        .task(id: store.computer.id) {
            #if DEBUG
            if DemoScreens.active { on = true; return }
            #endif
            on = try? await store.client?.scheduleMessages()
        }
    }

    private func set(_ next: Bool) async {
        guard !saving, let client = store.client else { return }
        saving = true
        defer { saving = false }
        on = next
        error = nil
        do {
            on = try await client.scheduleMessages(on: next)
        } catch {
            on = !next
            self.error = error.localizedDescription
        }
    }
}
