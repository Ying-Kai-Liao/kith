import KithKit
import Intents
import SwiftUI
import UserNotifications
import os

/// APNs and the push relay carry generic fallback text; the private title and text arrive
/// sealed to this account's push key (spec §6.7). Opening them is local work only: no network.
final class NotificationService: UNNotificationServiceExtension {
    override func didReceive(_ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void) {
        let info = request.content.userInfo
        if info["pc"] != nil || info["contactId"] != nil {
            contentHandler(Self.personChat(request.content, info: info))
            return
        }
        let message = request.content.categoryIdentifier == MessagePush.category
        guard let sealed = info["sealed"] as? String,
              let computerId = info["computerId"] as? String,
              let ctx = info["ctx"] as? String,
              let alert = DeviceIdentity.openPush(sealed: sealed, computerId: computerId, contextID: ctx) else {
            Logger(subsystem: "com.yingkailiao.kith.ios", category: "NotificationService")
                .error("Showing notification fallback: sealed content or shared key unavailable")
            contentHandler(message ? Self.unreadable(request.content) : request.content)
            return
        }
        guard let content = request.content.mutableCopy() as? UNMutableNotificationContent else {
            contentHandler(request.content)
            return
        }
        content.title = alert.title
        content.subtitle = message ? "" : alert.subtitle ?? ""
        content.body = alert.body
        let botId = info["botId"] as? String
        contentHandler(message
            ? Self.fromGroup(content, alert: alert, botId: botId, computerId: computerId, ctx: ctx)
            : Self.fromBot(content, alert: alert, botId: botId, computerId: computerId, ctx: ctx))
    }

    private static func unreadable(_ original: UNNotificationContent) -> UNNotificationContent {
        guard let content = original.mutableCopy() as? UNMutableNotificationContent else { return original }
        content.body = MessagePush.unreadable
        return content
    }

    /// The chat and every face known for it: what came with the alert, then this account's snapshot.
    private static func faces(_ alert: PushAlert, computerId: String, ctx: String) -> [Bot] {
        let store = SharedStore.activeContext
        let snapshot = store.id == ctx ? store.bots.filter { $0.computerId == computerId }.map(\.bot) : []
        return (alert.faces ?? []) + snapshot
    }

    /// A person's message: the group's picture, and the title kept as the computer wrote it ("Ines Duarte in Spring
    /// menu"). One sender carries that whole line, so iOS adds no group name under it. Without faces the plain
    /// notification stays.
    private static func fromGroup(_ content: UNMutableNotificationContent, alert: PushAlert, botId: String?, computerId: String, ctx: String) -> UNNotificationContent {
        let bots = faces(alert, computerId: computerId, ctx: ctx)
        guard let botId, let chat = bots.first(where: { $0.id == botId }) else { return content }
        let face = avatar(chat, members: chat.members.compactMap { id in bots.first { $0.id == id } })
        let conversation = "\(computerId)/\(chat.id)"
        let sender = INPerson(personHandle: INPersonHandle(value: conversation, type: .unknown), nameComponents: nil,
                              displayName: alert.title, image: face, contactIdentifier: nil, customIdentifier: conversation)
        let intent = INSendMessageIntent(recipients: nil, outgoingMessageType: .outgoingMessageText, content: content.body,
                                         speakableGroupName: nil, conversationIdentifier: conversation,
                                         serviceName: nil, sender: sender, attachments: nil)
        return communication(content, intent: intent)
    }

    private static func communication(_ content: UNMutableNotificationContent, intent: INSendMessageIntent) -> UNNotificationContent {
        let interaction = INInteraction(intent: intent, response: nil)
        interaction.direction = .incoming
        interaction.donate(completion: nil)
        return (try? content.updating(from: intent)) ?? content
    }

    /// A person-chat push: the generic alert stays unless the sealed row (`pc`) opens with this device's box key, then it
    /// shows who it is from and what they said. The app collects and acks the message itself; nothing is acked here.
    private static func personChat(_ original: UNNotificationContent, info: [AnyHashable: Any]) -> UNNotificationContent {
        guard let pc = info["pc"] as? [AnyHashable: Any],
              let contactId = info["contactId"] as? String ?? pc["contactId"] as? String,
              let content = original.mutableCopy() as? UNMutableNotificationContent,
              let body = PersonChatCodec.openPush(pc, contextID: SharedStore.activeContext.id) else { return original }
        content.title = SharedStore.activeContext.personNames[contactId] ?? original.title
        content.body = body.text
        return content
    }

    /// A communication notification shows the bot's face in place of the app icon; a group
    /// message shows the group's face with the speaking member's on it. Faces come with the alert,
    /// or (from an older host) from this account's snapshot; without either, or if the system
    /// refuses, the plain notification stays.
    private static func fromBot(_ content: UNMutableNotificationContent, alert: PushAlert, botId: String?, computerId: String, ctx: String) -> UNNotificationContent {
        let bots = faces(alert, computerId: computerId, ctx: ctx)
        guard let botId, let chat = bots.first(where: { $0.id == botId }) else { return content }
        let members = chat.members.compactMap { id in bots.first { $0.id == id } }
        let conversation = "\(computerId)/\(chat.id)"

        let intent: INSendMessageIntent
        if chat.isGroup, let speaker = bots.first(where: { $0.id == alert.from }) {
            // Two or more recipients make iOS lay it out as a group conversation.
            let me = INPerson(personHandle: INPersonHandle(value: "me", type: .unknown), nameComponents: nil,
                              displayName: nil, image: nil, contactIdentifier: nil, customIdentifier: nil, isMe: true)
            let others = members.filter { $0.id != speaker.id }.map { person($0, computerId: computerId, image: nil) }
            intent = INSendMessageIntent(recipients: [me] + others, outgoingMessageType: .outgoingMessageText, content: content.body,
                                         speakableGroupName: INSpeakableString(spokenPhrase: chat.name), conversationIdentifier: conversation,
                                         serviceName: nil, sender: person(speaker, computerId: computerId, image: avatar(speaker, members: [])), attachments: nil)
            if let face = avatar(chat, members: members) { intent.setImage(face, forParameterNamed: \.speakableGroupName) }
        } else {
            intent = INSendMessageIntent(recipients: nil, outgoingMessageType: .outgoingMessageText, content: content.body,
                                         speakableGroupName: nil, conversationIdentifier: conversation,
                                         serviceName: nil, sender: person(chat, computerId: computerId, image: avatar(chat, members: members)), attachments: nil)
        }
        return communication(content, intent: intent)
    }

    private static func person(_ bot: Bot, computerId: String, image: INImage?) -> INPerson {
        INPerson(personHandle: INPersonHandle(value: "\(computerId)/\(bot.id)", type: .unknown), nameComponents: nil,
                 displayName: bot.name, image: image, contactIdentifier: nil, customIdentifier: bot.id)
    }

    private static func avatar(_ bot: Bot, members: [Bot]) -> INImage? { ChatFace.image(bot, members: members) }
}
