import KithKit
import SwiftUI

/// A routine's own link and key: copy either, reveal or replace the key. Under "Its link" on the page of a routine that a
/// call to its link starts. When the host has no link for it, the part stays out rather than show an error.
struct RoutineWebhookPanel: View {
    let botId: String
    let routineId: String
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var webhook: RoutineWebhook?
    @State private var error: String?
    @State private var showKey = false
    @State private var copied: String?
    @State private var confirmRotate = false
    @State private var rotating = false
    /// The host has no link to show for this routine.
    @State private var unavailable = false

    var body: some View {
        if !unavailable {
            PageSection("Its link") {
                VStack(alignment: .leading, spacing: 14) {
                    if let webhook {
                        Field(webhook.url == nil ? "Local URL" : "URL") {
                            value(webhook.url ?? webhook.localUrl, copy: "url")
                        }
                        Field("Key") {
                            value(showKey ? webhook.key : String(repeating: "•", count: 16), copy: "key") {
                                IconButton(showKey ? "Hide key" : "Show key", systemImage: showKey ? "eye.slash" : "eye") {
                                    withAnimation(Motion.reduced(Motion.hover, reduceMotion)) { showKey.toggle() }
                                }
                                IconButton("Replace key", systemImage: "arrow.triangle.2.circlepath") { confirmRotate = true }
                                    .disabled(rotating || model.isOffline)
                            }
                        }
                        Text(note(webhook))
                            .font(.footnote).foregroundStyle(Palette.tertiary).padding(.leading, 4)
                            .fixedSize(horizontal: false, vertical: true)
                        // Only a link through the Kith cloud waits for the Mac; a local one is called on it.
                        if webhook.url != nil {
                            PageFooter("Waits up to 72 hours while the Mac is off.")
                        }
                    } else if let error {
                        PageErrorLine(error)
                    } else {
                        PageSkeleton(rows: 1)
                    }
                }
            }
            .task(id: routineId) { await load(rotate: false) }
            .kithDialog("Replace the key?", isPresented: $confirmRotate,
                          message: "Senders using the current key stop working until they get the new one.") { // pronoun-ok: about bots, agents or things
                [DialogAction("Replace key", destructive: true) { Task { await load(rotate: true) } }]
            }
        }
    }

    private func note(_ webhook: RoutineWebhook) -> String {
        guard webhook.url != nil else {
            return "The Kith cloud is off, so only this computer can send to it."
        }
        return "POST with Authorization: Bearer <key>. For GitHub, use content type application/json and the key as the secret. "
            + "Deliveries pass through the Kith cloud, which can read them." // pronoun-ok: about bots, agents or things
    }

    /// A selectable monospaced value with a copy button, plus any extra buttons.
    private func value(_ text: String, copy: String, @ViewBuilder extra: () -> some View = { EmptyView() }) -> some View {
        HStack(alignment: .center, spacing: 8) {
            Text(text)
                .font(.callout.monospaced())
                .lineLimit(2)
                .truncationMode(.middle)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            extra()
            IconButton(copied == copy ? "Copied" : "Copy", systemImage: copied == copy ? "checkmark" : "doc.on.doc") {
                guard let webhook else { return }
                Pasteboard.copy(copy == "key" ? webhook.key : webhook.url ?? webhook.localUrl)
                withAnimation(Motion.reduced(Motion.hover, reduceMotion)) { copied = copy }
            }
        }
        .padding(.vertical, 8)
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: 12))
    }

    private func load(rotate: Bool) async {
        #if DEBUG
        if DemoScreens.routines != nil, !rotate {
            let json = #"{"url":"https://hooks.kith.example/r/deploy-check","localUrl":"http://studio-mac.local:8787/r/deploy-check","key":"demo-key-0000","connected":true}"#
            webhook = try? JSONDecoder().decode(RoutineWebhook.self, from: Data(json.utf8))
            return
        }
        #endif
        guard let client = model.client else { error = "Connect to this computer to see the link."; return }
        rotating = rotate
        defer { rotating = false }
        do {
            let value = try await client.routineWebhook(botId: botId, id: routineId, rotate: rotate)
            withAnimation(Motion.reduced(Motion.hover, reduceMotion)) {
                webhook = value
                if rotate { copied = nil; showKey = true }
            }
            error = nil
        } catch {
            // Rotating a key that failed says why; a link that was never there leaves the part out.
            if rotate || webhook != nil { self.error = error.localizedDescription } else { unavailable = true }
        }
    }
}
