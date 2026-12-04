import KithKit
import SwiftUI

/// What an invited person is told on landing in a shared agent's chat or a room (designer onboard_gen.py WELCOME): who shared
/// what, what they can do with each agent, and starter chips over the box until their first message.
enum WelcomeLogic {
    /// "Kai shared Ada, Remy and Release crew with you".
    static func header(owner: String?, items: [HostContract.WelcomeItem]) -> String {
        let names = items.map(\.name)
        let list = names.count > 1 ? names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1] : (names.first ?? "agents")
        return "\(owner ?? "Someone") shared \(list) with you"
    }

    static func tag(_ level: HostContract.WelcomeLevel) -> String { level == .work ? "Can work" : "Can ask" }

    /// The meaning line under a level's tag.
    static func meaning(_ level: HostContract.WelcomeLevel, owner: String?) -> String {
        level == .work ? "Makes things for you here, on \(owner.map { "\($0)'s" } ?? "their") Mac" : "Answers questions, changes nothing"
    }

    /// The extra line of a 1:1 card for Can ask.
    static func asksOwner(owner: String?) -> String { "Asking it to make something asks \(owner ?? "the owner")." }

    /// The chips show until the person's own first message in the chat; none when the host sent none.
    static func showsStarters(_ starters: [String], sent: Bool) -> Bool {
        !sent && starters.contains { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    private static func key(_ botId: String) -> String { "welcomeSent.\(botId)" }
    static func hasSent(_ botId: String, defaults: UserDefaults = .standard) -> Bool { defaults.bool(forKey: key(botId)) }
    static func markSent(_ botId: String, defaults: UserDefaults = .standard) { defaults.set(true, forKey: key(botId)) }
}

/// The card at the top of an invitee's chat. `open` opens an agent's own chat.
struct WelcomeCard: View {
    let welcome: HostContract.Welcome
    /// A room's card lists its agents as rows; a 1:1 shows the one agent's level and line.
    let isRoom: Bool
    let open: (HostContract.WelcomeItem) -> Void

    private var owner: String? { welcome.ownerName }
    private var agents: [HostContract.WelcomeItem] { welcome.items.filter { $0.kind == .agent } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                if let owner { PersonFace(name: owner, id: owner, size: 28) }
                Text(WelcomeLogic.header(owner: owner, items: welcome.items)).kithText(.agentName).foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(14)
            if isRoom {
                ForEach(agents, id: \.id) { item in
                    Divider().padding(.leading, 14)
                    Button { open(item) } label: {
                        HStack(spacing: 10) {
                            PersonChatAgentFace(agent: item.id, name: item.name, size: 30)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(item.name).kithText(.agentName).foregroundStyle(Palette.ink)
                                    levelTag(item.level)
                                }
                                Text(WelcomeLogic.meaning(item.level, owner: owner)).kithText(.secondary).foregroundStyle(Palette.muted)
                            }
                            Spacer(minLength: 0)
                            Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(Palette.muted)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 10).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            } else if let item = agents.first {
                Divider().padding(.leading, 14)
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        levelTag(item.level)
                        Text(WelcomeLogic.meaning(item.level, owner: owner)).kithText(.secondary).foregroundStyle(Palette.muted)
                    }
                    if item.level == .ask {
                        Text(WelcomeLogic.asksOwner(owner: owner)).kithText(.secondary).foregroundStyle(Palette.muted)
                    }
                }
                .padding(14)
            }
        }
        .background(Palette.background, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
        .padding(.horizontal, 16).padding(.vertical, 8)
        .accessibilityElement(children: .contain)
    }

    private func levelTag(_ level: HostContract.WelcomeLevel) -> some View {
        Text(WelcomeLogic.tag(level)).font(.system(size: 11, weight: .semibold)).foregroundStyle(Palette.ink2)
            .padding(.horizontal, 7).padding(.vertical, 2).background(Palette.panel, in: Capsule())
    }
}

/// The designer's `.st` chip row: white, 1px line, rounded; a tap sends the words as the person's own message.
struct StarterChips: View {
    let starters: [String]
    let send: (String) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(starters, id: \.self) { text in
                    Button { send(text) } label: {
                        Text(text).kithText(.secondary).foregroundStyle(Palette.ink)
                            .padding(.horizontal, 12).padding(.vertical, 7)
                            .background(Palette.background, in: RoundedRectangle(cornerRadius: 17, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 17, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
                    }
                    .buttonStyle(PressScale())
                }
            }
            .padding(.horizontal, 16)
        }
    }
}
