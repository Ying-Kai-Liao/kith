import KithKit
import Foundation

extension PersonChatStore {
    /// The first line of the chat with someone this account just added: "You added <name>". Local only, once per epoch.
    public func noteAddedByMe(_ contact: Contact, via: ContactAddVia) {
        add(PersonChatItem(id: "added-\(contact.epoch)", contactId: contact.contactId, kind: .addedByMe, text: via.rawValue, at: nowMs, epoch: contact.epoch))
        persist()
    }

    /// After this account added `contact` by code: one sealed message whose system slot says `contactAdded` (and how), so
    /// the other side's chat reads "<name> added you · From your link". Best effort and one try per directory change: the
    /// add itself stands whether or not this reaches the other side. The cloud queues it like any person-chat message, so it
    /// takes the existing push path and no new push kind.
    public func announceAdded(_ contact: Contact, via: ContactAddVia, myName: String?) async {
        let id = contact.contactId
        let msgId = newMsgId()
        let share = HostContract.ShareSystemEvent(event: .contactAdded, ofUser: sealer.userId, via: via.rawValue)
        // The fallback text is what an app that doesn't know the event shows.
        let text = myName.map { "\($0) added you" } ?? "Someone added you"
        var epoch = contact.epoch
        var directory = contact.directory
        for _ in 0..<3 {
            guard let dir = directory else { return }
            do {
                let message = try sealer.seal(text: text, ts: nowMs, contactId: id, epoch: epoch, msgId: msgId, directory: dir, share: share)
                let answer = try await cloud.sendPersonChat(id, message)
                switch answer.status {
                case .ok, .duplicate, .contactEnded, .unknown:
                    return
                case .staleEpoch:
                    await loadContacts()
                    guard let fresh = self.contact(id), fresh.live else { return }
                    (epoch, directory) = (fresh.epoch, fresh.directory)
                case .recipientsChanged:
                    directory = answer.directory
                }
            } catch {
                return
            }
        }
    }
}
