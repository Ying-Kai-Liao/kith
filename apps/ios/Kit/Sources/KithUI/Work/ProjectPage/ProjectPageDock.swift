import KithKit
import SwiftUI

/// "Ask about Kith…": Crew's own `ChatDock` with the project's routing in its accessory slot. The message goes to the
/// kind's agent with the project attached; the chip names who, and another chip changes it.
struct ProjectPageDock: View {
    let composer: ProjectComposer
    let project: String
    let source: WorkSource?
    /// The bar's faces, in order: the chips after the target follow them.
    var members: [String] = []
    let onOpenChat: ((_ chat: String) -> Void)?
    @State private var dictation = HomeDictation()

    var body: some View {
        ChatDock(text: Binding(get: { composer.text }, set: { composer.edit($0) }), placeholder: "Ask about \(project)\u{2026}",
                 showsCall: false, onSend: send,
                 onMic: { dictation.toggle(current: composer.text) { composer.edit($0) } },
                 sendStyle: composer.canSend ? .ink : .muted, micListening: dictation.listening,
                 canSend: composer.canSend, showsPlus: false) {
            accessory
        }
        .padding(.bottom, 4)
        // Swallow taps in the dock's gaps so they never reach a row scrolling beneath it.
        .background(Color.clear.contentShape(Rectangle()).onTapGesture {})
        .onDisappear { dictation.stop() }
    }

    private func send() {
        dictation.stop()
        Task { await composer.send() }
    }

    private var accessory: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let sent = composer.sent {
                HStack {
                    Text("Sent to \(composer.name(of: sent.agent))").font(KithText.secondary.font).foregroundStyle(Palette.muted)
                    if let onOpenChat {
                        Button("Open") { onOpenChat(sent.chat) }.font(KithText.secondary.font).foregroundStyle(Palette.muted)
                    }
                }
            }
            if let error = composer.error { Text(error).font(KithText.secondary.font).foregroundStyle(Palette.negative) }
            chips
        }
        .padding(.horizontal, 14).padding(.top, 10)
    }

    /// Who it goes to first and filled; the rest as outlines.
    private var chips: some View {
        let picked = composer.target
        let all = composer.agents
        // `all` is by name; the target first, then whoever the bar shows, in its order, then the rest.
        func rank(_ agent: ProjectComposer.Agent) -> Int {
            if agent.id == picked { return -1 }
            return members.firstIndex(of: agent.id) ?? members.count
        }
        let ordered = all.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }.map(\.element)
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(ordered) { agent in
                    Button { composer.choose(agent.id) } label: {
                        HStack(spacing: 5) {
                            FeedFace(bot: source?.bot(agent.id), agent: agent.name, size: 18)
                            Text("@\(agent.name)").font(KithText.label.font)
                                .fontWeight(agent.id == picked ? .semibold : .regular)
                                .foregroundStyle(Palette.ink)
                        }
                        .padding(.leading, 6).padding(.trailing, 10).padding(.vertical, 4)
                        .background(Palette.bubbleAgent, in: Capsule())
                        .overlay(Capsule().strokeBorder(agent.id == picked ? Palette.ink : Color.clear, lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(agent.id == picked ? .isSelected : [])
                }
            }
        }
    }
}

extension WorkSource {
    /// The dock's composer for one project: sends through this computer's chat with the agent, project attached.
    func composer(project: String, owner: String?) -> ProjectComposer {
        let store = store
        let bots = bots
        return ProjectComposer(
            project: project, owner: owner,
            chats: { store.map { Array($0.bots.values) } ?? Array(bots().values) },
            startChat: { agent in
                guard let store else { throw HostError.unreachable }
                return try await store.startChat(agent: agent)
            },
            post: { botId, text, project, nonce in
                guard let client = store?.client else { throw HostError.unreachable }
                _ = try await client.send(botId: botId, text: text, clientNonce: nonce, start: .project(project))
            })
    }
}
