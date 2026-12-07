import Intents
import KithKit

/// Outgoing message donations: each message the owner sends to one of their agents is donated as an
/// `INSendMessageIntent`, so iOS can suggest the agent as a conversation in the share sheet's top row. The ids match the
/// incoming donations the notification extension makes (`<computerId>/<botId>`), which is what the share extension reads.
enum ChatDonation {
    /// The conversation id, shared with NotificationService's incoming donations.
    static func conversation(computerId: String, botId: String) -> String { "\(computerId)/\(botId)" }

    /// Only the owner's own, shown agents. A guest, a hidden or missing chat and the demo screens never donate.
    static func shouldDonate(bot: Bot?, isOwner: Bool, demo: Bool) -> Bool {
        guard isOwner, !demo, let bot else { return false }
        return !bot.hidden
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

    /// Renders the face and donates after the caller's own work, so a send's local echo never waits on it. Failures are ignored.
    @MainActor static func donate(chat: Bot, members: [Bot], computerId: String) {
        Task { @MainActor in
            await Task.yield()
            let face = ChatFace.image(chat, members: chat.isGroup ? members : [])
            let interaction = INInteraction(intent: intent(chat: chat, members: members, computerId: computerId, face: face), response: nil)
            interaction.direction = .outgoing
            interaction.groupIdentifier = conversation(computerId: computerId, botId: chat.id)
            try? await interaction.donate()
        }
    }

    /// A deleted chat stops being suggested.
    static func forget(botId: String, computerId: String) {
        INInteraction.delete(with: conversation(computerId: computerId, botId: botId)) { _ in }
    }
}
