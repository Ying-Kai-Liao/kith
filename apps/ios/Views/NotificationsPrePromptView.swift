import KithKit
import KithUI
import SwiftUI

/// The one-time ask an invited person sees after joining, before the system's notification prompt: what Kith will
/// tap them for, and what it never will. Never shown to the owner (only the invite flow presents it).
struct NotificationsPrePromptView: View {
    let owner: String
    let agent: String
    let turnOn: () -> Void
    let notNow: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("Kith taps you only when it's your turn")
                .font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
            VStack(alignment: .leading, spacing: 16) {
                row(yes: true, "A question for you", "\(agent) needs your pick, or an OK")
                row(yes: true, "\(owner) writes to you", "In your chat with \(owner), or your name in a group")
                row(yes: false, "Never for progress", "Finished work waits in your Feed")
            }
            Spacer(minLength: 0)
            VStack(spacing: 10) {
                Button("Turn on", action: turnOn).buttonStyle(.primary)
                Button("Not now", action: notNow).buttonStyle(.secondary)
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.background)
    }

    private func row(yes: Bool, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: yes ? "checkmark" : "xmark")
                .font(.subheadline.weight(.bold))
                .foregroundStyle(yes ? Palette.added : Palette.secondary)
                .frame(width: 20)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                Text(detail).font(.subheadline).foregroundStyle(Palette.secondary)
            }
        }
    }
}

extension View {
    /// Shows the pre-prompt once per install when `ready` turns true, and only while the system hasn't been asked.
    func notificationsPrePrompt(ready: Bool, owner: String, agent: String) -> some View {
        modifier(NotificationsPrePrompt(ready: ready, owner: owner, agent: agent))
    }
}

private struct NotificationsPrePrompt: ViewModifier {
    static let seenKey = "notificationsPrePromptShown"
    let ready: Bool
    let owner: String
    let agent: String
    @State private var show = false

    func body(content: Content) -> some View {
        content
            .task(id: ready) {
                guard ready, !UserDefaults.standard.bool(forKey: Self.seenKey),
                      await PushRegistrar.shared.isAllowed() == nil else { return }
                // Marked on showing, not on answering: at most once, even if the app is closed first.
                UserDefaults.standard.set(true, forKey: Self.seenKey)
                show = true
            }
            .sheet(isPresented: $show) {
                NotificationsPrePromptView(owner: owner, agent: agent, turnOn: {
                    show = false
                    Task { _ = await PushRegistrar.shared.requestAuthorization() }
                }, notNow: { show = false })
                .presentationDetents([.medium])
            }
    }
}
