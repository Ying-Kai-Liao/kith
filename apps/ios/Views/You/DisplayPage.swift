import KithKit
import KithUI
import SwiftUI

/// You › Display: how Kith looks and how chats are ordered on this iPhone.
struct DisplayPage: View {
    @Environment(AccountStore.self) private var accounts
    @AppStorage(AppearancePreference.key) private var appearance = AppearancePreference.system.rawValue
    @AppStorage(TextSizePreference.key) private var textSize = TextSizePreference.system.rawValue
    @AppStorage(CrewOrderMode.storageKey) private var crewOrder = CrewOrderMode.automatic.rawValue

    /// Reply cards are the computer owner's switch; a person invited to one has no computer of their own to set it on.
    private var owner: BotStore? {
        let owned = accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }.first
        #if DEBUG
        // The demo has no host to ask, so its shot gets the first computer to show the section.
        if DemoScreens.name == "you-display" { return owned ?? accounts.computers.compactMap { accounts.store(for: $0.id) }.first }
        #endif
        return owned
    }

    var body: some View {
        InnerPage("Display", back: "You") {
            TileIcon(systemName: "sun.max").frame(width: 36, height: 36)
        } context: {
            PageContextLine("This iPhone")
        } content: {
            ChatPreview()
            PageSection("Look") {
                PageGrid {
                    SettingMenuRow("Appearance", icon: "circle.lefthalf.filled", selection: $appearance,
                                   options: AppearancePreference.allCases.map { ($0.rawValue, $0.label) })
                    SettingMenuRow("Text size", icon: "textformat.size", selection: $textSize,
                                   options: TextSizePreference.allCases.map { ($0.rawValue, $0.label) })
                }
            }
            PageSection("Chats") {
                PageGrid {
                    SettingMenuRow("Chat order", icon: "person.2", selection: $crewOrder,
                                   options: CrewOrderMode.allCases.map { ($0.rawValue, $0.label) })
                }
            }
            if let owner {
                ReplyCardsPageSection(store: owner)
            }
        }
    }
}

/// Two bubbles on the sky, so a change of appearance or text size shows at once.
private struct ChatPreview: View {
    var body: some View {
        PreviewSky {
            VStack(alignment: .trailing, spacing: 8) {
                Text("Can you check the backup?")
                    .font(.body).foregroundStyle(Palette.text)
                    .padding(.horizontal, 14).padding(.vertical, 10)
                    .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                HStack(alignment: .top, spacing: 8) {
                    BotAvatar(portrait: nil, id: "devops", size: 22).padding(.top, 2)
                    Text("Last night's backup finished at 3:12. The drive has room for 9 more days.")
                        .font(.body).foregroundStyle(Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(16)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Preview of a chat")
    }
}

/// The owner's switch for reply cards, in the page kit. Hidden until the host answers, so an older host never shows it.
private struct ReplyCardsPageSection: View {
    let store: BotStore
    @State private var on: Bool?
    @State private var error: String?

    var body: some View {
        if let on {
            PageSection("Replies") {
                PageGrid {
                    SettingToggleRow("Result cards", subtitle: "Long replies open as a card", icon: "rectangle.on.rectangle",
                                     isOn: Binding(get: { on }, set: { next in Task { await set(next) } }))
                }
                if let error { PageErrorLine(error) }
            }
        } else {
            Color.clear.frame(height: 0)
                .task(id: store.computer.id) {
                    #if DEBUG
                    if DemoScreens.name == "you-display" { on = true; return }
                    #endif
                    on = try? await store.client?.replyCards()
                }
        }
    }

    private func set(_ next: Bool) async {
        guard let client = store.client else { return }
        on = next
        error = nil
        do {
            on = try await client.replyCards(enabled: next)
        } catch {
            on = !next
            self.error = error.localizedDescription
        }
    }
}
