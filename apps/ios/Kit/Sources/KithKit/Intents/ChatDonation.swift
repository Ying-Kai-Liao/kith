import Intents

/// Outgoing message donations: each message the owner sends to one of their agents is donated as an
/// `INSendMessageIntent`, so iOS can suggest the agent as a conversation in the share sheet's top row. The ids match the
/// incoming donations the notification extension makes (`<computerId>/<botId>`), which is what the share extension reads.
/// Lives in KithKit so the share extension can donate too, from the cached face, when a share is queued.
public enum ChatDonation {
    /// The conversation id, shared with NotificationService's incoming donations.
    public static func conversation(computerId: String, botId: String) -> String { "\(computerId)/\(botId)" }

    /// Only the owner's own, shown agents. Never a guest account, a hidden or missing chat, an agent shared from someone
    /// else's Mac, a bot guest, a person's chat or the demo screens. A room only when every member is one of the owner's
    /// own shown agents and no invited person sits in it (`withPeople`).
    public static func shouldDonate(bot: Bot?, members: [Bot?] = [], isOwner: Bool, demo: Bool, withPeople: Bool = false) -> Bool {
        guard isOwner, !demo, let bot, !bot.hidden, bot.botGuest == nil, bot.welcome == nil else { return false }
        guard bot.isGroup else { return true }
        guard !withPeople, !bot.members.isEmpty, members.count == bot.members.count else { return false }
        return members.allSatisfy { $0.map { !$0.hidden && !$0.isGroup && $0.botGuest == nil && $0.welcome == nil } ?? false }
    }

    static func person(_ bot: Bot, computerId: String, image: INImage? = nil) -> INPerson {
        INPerson(personHandle: INPersonHandle(value: conversation(computerId: computerId, botId: bot.id), type: .unknown),
                 nameComponents: nil, displayName: bot.name, image: image, contactIdentifier: nil, customIdentifier: bot.id)
    }

    /// A group is a named conversation with its members as recipients, as iOS lays out the incoming one; a chat with one
    /// agent has that agent as the only recipient. The text stays out: suggestions need the target, not the message.
    static func intent(chat: Bot, members: [Bot], computerId: String, face: INImage? = nil) -> INSendMessageIntent {
        let id = conversation(computerId: computerId, botId: chat.id)
        if chat.isGroup {
            let intent = INSendMessageIntent(recipients: members.map { person($0, computerId: computerId) },
                                             outgoingMessageType: .outgoingMessageText, content: nil,
                                             speakableGroupName: INSpeakableString(spokenPhrase: chat.name), conversationIdentifier: id,
                                             serviceName: nil, sender: nil, attachments: nil)
            if let face { intent.setImage(face, forParameterNamed: \.speakableGroupName) }
            return intent
        }
        return INSendMessageIntent(recipients: [person(chat, computerId: computerId, image: face)],
                                   outgoingMessageType: .outgoingMessageText, content: nil, speakableGroupName: nil,
                                   conversationIdentifier: id, serviceName: nil, sender: nil, attachments: nil)
    }

    /// Donates the chat as an outgoing message (the caller has checked `shouldDonate`). Off the caller's path: the face
    /// comes from the App Group cache, drawn once per face. Failures are ignored. Callable from the app and the share extension.
    public static func donate(chat: Bot, members: [Bot], computerId: String) {
        Task.detached(priority: .utility) {
            let face = ChatFace.cachedImage(chat, members: chat.isGroup ? members : [], computerId: computerId)
            let interaction = INInteraction(intent: intent(chat: chat, members: members, computerId: computerId, face: face), response: nil)
            interaction.direction = .outgoing
            interaction.groupIdentifier = conversation(computerId: computerId, botId: chat.id)
            try? await interaction.donate()
        }
    }

    /// A deleted, archived or hidden chat stops being suggested.
    public static func forget(botId: String, computerId: String) {
        INInteraction.delete(with: conversation(computerId: computerId, botId: botId)) { _ in }
    }

    /// Signing out or starting over: nothing of this phone's chats is suggested any more.
    public static func forgetAll() {
        INInteraction.deleteAll { _ in }
    }
}
