import KithKit
import SwiftUI

/// The code owner's banner (people-share board, step 4): "<name> added you · You can message each other now", with Message;
/// "New chat" in place of the first part when the person has no name.
/// It drops in over the top of whatever is up, including the Add people sheet on My code, and leaves by itself.
public struct PeopleAddedBanner: View {
    let chats: PersonChatStore?
    let message: (String) -> Void

    public init(chats: PersonChatStore?, message: @escaping (_ contactId: String) -> Void) {
        self.chats = chats
        self.message = message
    }

    public var body: some View {
        ZStack {
            if let banner = chats?.addedBanner {
                HStack(spacing: 10) {
                    PersonFace(name: banner.name, id: chats?.contact(banner.contactId)?.other.userId ?? banner.contactId, size: 36)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(PersonChatWords.bannerTitle(banner.name)).font(.system(size: 14.5, weight: .semibold)).foregroundStyle(Palette.ink)
                        Text("You can message each other now").font(.system(size: 12.5)).foregroundStyle(Palette.muted)
                    }
                    Spacer(minLength: 0)
                    Button {
                        chats?.addedBanner = nil
                        message(banner.contactId)
                    } label: {
                        Text("Message").font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Palette.background)
                            .padding(.horizontal, 14).frame(height: 32).background(Palette.text, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 12).padding(.vertical, 10)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
                .shadow(color: .black.opacity(0.2), radius: 17, y: 5)
                .padding(.horizontal, 10).padding(.top, 8)
                .frame(maxHeight: .infinity, alignment: .top)
                .transition(.move(edge: .top).combined(with: .opacity))
                .task(id: banner) {
                    #if DEBUG
                    if DemoScreens.active { return }
                    #endif
                    try? await Task.sleep(for: .seconds(6))
                    if chats?.addedBanner == banner { chats?.addedBanner = nil }
                }
                .accessibilityElement(children: .combine)
            }
        }
        .animation(.spring(duration: 0.4), value: chats?.addedBanner)
        .allowsHitTesting(chats?.addedBanner != nil)
    }
}
