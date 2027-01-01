import KithKit
import Foundation

/// How people and devices are named in a person chat. Never a pronoun, never a device's own name.
public enum PersonChatNames {
    /// What a contact is called when no source has a name.
    public static let placeholder = PersonName.noName
    public static let deleted = "Deleted account"
    /// What a chat ended by the system says: nobody removed anybody.
    public static let deletedLine = "This account was deleted"

    /// The Mac's name for the person wins over the cloud's, which is often empty.
    public static func display(_ contact: Contact, person: HostPerson?) -> String {
        if let person, let name = PersonName.usable(person.name), PersonName.isName(name) { return name }
        return display(contact)
    }

    /// Never made from the email: the cloud gives both sides of an invite contact the other's address.
    public static func display(_ contact: Contact) -> String {
        known(contact) ?? (contact.endedBy == .system ? deleted : placeholder)
    }

    /// The contact's own name, nil when there is none: for the one who invited this person, who is never "A guest"
    /// (`InviteeCrew` has the fallback).
    public static func known(_ contact: Contact) -> String? { PersonName.usable(contact.other.name).flatMap { PersonName.isName($0) ? $0 : nil } }

    /// The platform as a person says it: "iPhone", "Web browser".
    public static func platform(_ raw: String) -> String {
        switch raw.lowercased() {
        case "ios": "iPhone"
        case "ipados": "iPad"
        case "web": "Web browser"
        case "windows": "Windows PC"
        case "macos", "mac": "Mac"
        case "android": "Android phone"
        case "linux": "Linux computer"
        default: raw.isEmpty ? "device" : raw.prefix(1).uppercased() + raw.dropFirst()
        }
    }
}

/// The lines of a one-to-one chat that say who did what. `name` is what `PersonChatNames.display` gives, worked out when
/// shown, so a name that arrives later replaces these words on old lines too. With no name the other person may be the
/// owner who did the inviting, so no line calls them "A guest".
public enum PersonChatWords {
    private static func from(_ via: String) -> String { via == "scan" ? "From your code" : "From your link" }

    public static func addedYou(_ name: String, via: String) -> String {
        (PersonName.isName(name) ? "\(name) added you" : "You were added as a contact") + " · \(from(via))"
    }

    public static func addedYouBack(_ name: String) -> String {
        PersonName.isName(name) ? "\(name) added you back" : "You were added back"
    }

    /// The banner's title: with no name it says what there is now, not who did it.
    public static func bannerTitle(_ name: String) -> String { PersonName.isName(name) ? "\(name) added you" : "New chat" }

    /// The sealed message's text, which an app that doesn't know the event shows; `myName` is the sender's own.
    public static func contactAddedText(myName: String?) -> String {
        let mine = PersonName.shown(myName)
        return PersonName.isName(mine) ? "\(mine) added you" : "You were added as a contact"
    }

    public static func youAdded(_ name: String, when: String) -> String { "You added \(PersonName.mention(name)) · \(when)" }
    public static func youAddedBack(_ name: String) -> String { "You added \(PersonName.mention(name)) back" }
    public static func youRemoved(_ name: String) -> String { "You removed \(PersonName.mention(name))" }
    public static func removedYou(_ name: String) -> String { "\(PersonName.sentence(name)) removed you" }
    public static func wasRemoved(_ name: String) -> String { "\(PersonName.sentence(name)) was removed" }
    public static func cantMessageYou(_ name: String) -> String { "\(PersonName.sentence(name)) can't message you." }

    public static func newDevice(_ name: String, computer: Bool, platform: String) -> String {
        "\(PersonName.sentence(name)) added " + (computer ? "a computer" : "a new device: \(platform)")
    }

    public static func addBack(_ name: String) -> String { "Add \(PersonName.mention(name)) back" }
    public static func addBackMessage(_ name: String) -> String {
        "\(PersonName.sentence(name)) gets back the agents and rooms from before, and you can message each other again."
    }

    public static func copyStays(_ name: String) -> String {
        "\(InviteeCrew.possessive(PersonName.sentence(name))) copy stays with \(PersonName.mention(name))."
    }

    public static func notTalked(_ name: String) -> String { "You and \(PersonName.mention(name)) haven't talked in Kith yet" }
    public static func message(_ name: String) -> String { "Message \(PersonName.mention(name))" }
    public static func shareAgent(_ name: String) -> String { "Share an agent with \(PersonName.mention(name))" }

    public static func joined(_ name: String, agent: String) -> String {
        "\(InviteeCrew.possessive(PersonName.sentence(name))) \(agent) joined for this question · sees this chat only"
    }
}

/// What sits where the composer is. Pure, so it is tested: a removed contact has no composer.
public enum PersonChatFooter: Equatable, Sendable {
    case composer
    /// Kai removed them: "Jasmine can't message you." and Undo.
    case undoBar
    /// The other person ended it (or the system did): read-only, with Delete.
    case readOnlyBar
    /// This device can't take part (no box key).
    case unavailable

    public static func of(_ contact: Contact, canRead: Bool = true) -> PersonChatFooter {
        guard canRead else { return .unavailable }
        if contact.live { return .composer }
        // Undo is the one who removed, whichever side added whom; the other side only reads.
        return contact.endedBy == .me ? .undoBar : .readOnlyBar
    }
}

/// The word under a message of mine: "Sent" on the newest only, gone once they reply.
public enum PersonChatCaption: Equatable, Sendable {
    case sending, waiting, sent, notSentRetry, notSentRemoved

    /// `items` oldest first; the caption of `item` in it, nil for none.
    public static func of(_ item: PersonChatItem, in items: [PersonChatItem], showSending: Bool = true) -> PersonChatCaption? {
        guard item.kind == .mine, item.author == nil, let delivery = item.delivery else { return nil }
        switch delivery {
        case .sending: return showSending ? .sending : nil
        case .waiting: return .waiting
        case .failed: return .notSentRetry
        case .failedRemoved: return .notSentRemoved
        case .sent:
            // The last message of the thread, and it is mine.
            return items.last(where: \.isMessage)?.id == item.id ? .sent : nil
        }
    }
}

/// One Crew row of a contact (spec §3.4).
public struct PersonChatRow: Identifiable, Equatable, Sendable {
    public var id: String { contactId }
    public var contactId: String
    public var name: String
    public var line: String
    public var failed: Bool
    /// Milliseconds; 0 for no messages yet.
    public var at: Int64
    public var unread: Int
    public var removed: Bool
    /// This contact invited me. Offers Pin and Unpin and the People chip; whether the row is on top is
    /// `InviteeCrew.isPinned`.
    public var pinned: Bool
    /// Any message in the thread, sent or received.
    public var hasMessages = false
    /// An ended contact nobody wrote to is nothing to show.
    public var worthARow: Bool { !removed || hasMessages }

    /// The chat's own row in Crew, when no listed person claims the contact.
    public var crewId: String { "chat/\(contactId)" }

    public func orderItem(pinned: Bool) -> CrewOrderItem {
        CrewOrderItem(id: crewId, pinned: pinned, position: 0, lastAt: at, isPerson: true)
    }
}

extension PersonChatStore {
    /// The contacts as Crew rows, newest message first; a chat the removed person deleted is not a row.
    public var rows: [PersonChatRow] {
        guard ready else { return [] }
        return contacts.compactMap { row(for: $0) }.sorted { ($0.at, $0.name) > ($1.at, $1.name) }
    }

    public func row(for contact: Contact, person: HostPerson? = nil) -> PersonChatRow? {
        let id = contact.contactId
        guard ready, state(id).hiddenAtEpoch == nil else { return nil }
        let name = PersonChatNames.display(contact, person: person)
        let thread = items(id)
        let last = thread.last(where: \.isMessage)
        var line = "No messages yet"
        var failed = false
        var at = thread.last?.at ?? 0
        if !contact.live {
            line = switch contact.endedBy {
            case .me: PersonChatWords.youRemoved(name)
            case .system: PersonChatNames.deletedLine
            default: PersonChatWords.removedYou(name)
            }
            at = contact.endedAt ?? at
        } else if let last {
            at = last.at
            switch last.kind {
            case .mine where last.delivery == .failed || last.delivery == .failedRemoved:
                line = "Not sent"
                failed = true
            case _ where last.author != nil: line = "\(last.author?.name ?? ""): " + ReplyQuoteText.split(last.text).body
            case .mine: line = "You: " + ReplyQuoteText.split(last.text).body
            default: line = ReplyQuoteText.split(last.text).body
            }
        }
        return PersonChatRow(contactId: id, name: name, line: line, failed: failed, at: at, unread: unread(id), removed: !contact.live,
                             pinned: contact.role == .invitee, hasMessages: last != nil)
    }
}

/// Day dividers and times, in the app's language and not the device's locale (a Chinese-locale phone showed "週三"
/// inside English copy in the Feed).
public enum PersonChatTime {
    public static func dayLabel(for ms: Int64, now: Date = .now, calendar: Calendar = .current, locale: Locale = appLocale) -> String {
        let date = Date(timeIntervalSince1970: Double(ms) / 1000)
        if calendar.isDate(date, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) { return "Yesterday" }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 99
        let f = DateFormatter()
        f.locale = locale
        f.calendar = calendar
        if days > 0, days < 7 {
            f.dateFormat = "EEEE"
        } else {
            f.dateFormat = calendar.isDate(date, equalTo: now, toGranularity: .year) ? "d MMM" : "d MMM yyyy"
        }
        return f.string(from: date)
    }

    /// The time on a Crew row: "9:41" today, the weekday for the week, else "28 Nov".
    public static func rowLabel(for ms: Int64, now: Date = .now, calendar: Calendar = .current, locale: Locale = appLocale) -> String {
        let date = Date(timeIntervalSince1970: Double(ms) / 1000)
        if calendar.isDate(date, inSameDayAs: now) {
            let f = DateFormatter()
            f.locale = locale
            f.calendar = calendar
            f.dateFormat = "H:mm"
            return f.string(from: date)
        }
        let label = dayLabel(for: ms, now: now, calendar: calendar, locale: locale)
        if label == "Yesterday" || label.first?.isNumber == true { return label }
        let f = DateFormatter()
        f.locale = locale
        f.calendar = calendar
        f.dateFormat = "EEE"
        return f.string(from: date)
    }

    public static var appLocale: Locale { Locale(identifier: Bundle.main.preferredLocalizations.first ?? "en") }
}

/// A person chat opens in Crew's navigation stack, which is a path of `BotReference`s: the contact rides in one, under
/// a computer id no real computer has.
public enum PersonChatRoute {
    static let computerId = "person-chat"

    public static func ref(_ contactId: String) -> BotReference { BotReference(accountId: nil, computerId: computerId, botId: contactId) }

    public static func contactId(of ref: BotReference) -> String? { ref.computerId == computerId ? ref.botId : nil }
}

/// Which contact is a person of a computer's people list: the account id links them. A person without one (an older
/// host, or not joined yet) falls back to the name: the one contact with that name, or none when it is
/// missing or ambiguous. The placeholder name never matches.
public enum PersonChatMatch {
    public static func contact(for person: HostPerson, in contacts: [Contact]) -> Contact? {
        if let userId = person.userId, !userId.isEmpty {
            // A re-invite leaves an ended contact beside the live one: the live one, else the newest epoch.
            return contacts.filter { $0.other.userId == userId }
                .max { ($0.live ? 1 : 0, $0.epoch) < ($1.live ? 1 : 0, $1.epoch) }
        }
        let name = person.name.trimmingCharacters(in: .whitespaces).lowercased()
        guard !name.isEmpty, name != PersonChatNames.placeholder.lowercased(), name != PersonName.nobody.lowercased(),
              name != PersonChatNames.deleted.lowercased() else { return nil }
        let found = contacts.filter { PersonChatNames.display($0).lowercased() == name }
        return found.count == 1 ? found[0] : nil
    }

    /// The contacts that no listed person claims: they get a row of their own.
    public static func unmatched(_ contacts: [Contact], people: [HostPerson]) -> [Contact] {
        let claimedContacts = people.compactMap { contact(for: $0, in: contacts) }
        let claimed = Set(claimedContacts.map(\.contactId))
        // A second contact of the same account (a re-invite) is the same person, not another row.
        let accounts = Set(claimedContacts.map(\.other.userId))
        return contacts.filter { !claimed.contains($0.contactId) && !accounts.contains($0.other.userId) }
    }

    /// One entry per person: the same person on two of the owner's computers (same cloud account, or the same chat
    /// contact) keeps the one seen most recently. Never by display name. Order of the rest is kept.
    public static func distinct(_ people: [CrewPerson], contacts: [Contact]) -> [CrewPerson] {
        func key(_ p: CrewPerson) -> String {
            if let userId = p.person.userId, !userId.isEmpty { return "user/" + userId }
            if let contact = contact(for: p.person, in: contacts) { return "contact/" + contact.contactId }
            return p.id
        }
        var best: [String: CrewPerson] = [:]
        for p in people {
            let k = key(p)
            if let held = best[k], held.lastAt >= p.lastAt { continue }
            best[k] = p
        }
        return people.filter { best[key($0)]?.id == $0.id }
    }
}
