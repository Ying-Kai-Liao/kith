import KithKit
import Foundation

extension PersonChatStore {
    /// What a send is waiting out between tries: the first is at once, then about 20 seconds in all.
    static let retryDelays: [Duration] = [.zero, .seconds(4), .seconds(14)]

    /// Sends `text` to the contact. Returns the message id, or nil when there was nothing to send.
    @discardableResult
    public func send(_ text: String, to contactId: String) async -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed.count <= Self.characterLimit, let contact = contact(contactId), contact.live else { return nil }
        let msgId = newMsgId()
        add(PersonChatItem(id: msgId, contactId: contactId, kind: .mine, text: trimmed, at: nowMs, epoch: contact.epoch, delivery: .sending))
        persist()
        await transmit(msgId, contactId: contactId)
        return msgId
    }

    /// Try Again on a failed message: the same message id, so a copy the cloud already took is not doubled.
    public func retry(_ msgId: String, in contactId: String) async {
        guard let item = state(contactId).items.first(where: { $0.id == msgId }), item.delivery == .failed else { return }
        setDelivery(.sending, msgId, contactId)
        await transmit(msgId, contactId: contactId)
    }

    /// Delete on a failed message: gone from this phone only (it never reached the cloud).
    public func delete(_ msgId: String, in contactId: String) {
        mutate(contactId) { $0.items.removeAll { $0.id == msgId && ($0.delivery == .failed || $0.delivery == .failedRemoved) } }
        persist()
    }

    /// The network is back: messages that were waiting go out.
    public func resendWaiting() async {
        for (contactId, state) in snapshot.contacts {
            for item in state.items where item.delivery == .waiting {
                await transmit(item.id, contactId: contactId)
            }
        }
    }

    func setDelivery(_ delivery: PersonChatItem.Delivery, _ msgId: String, _ contactId: String) {
        mutate(contactId) { state in
            if let i = state.items.firstIndex(where: { $0.id == msgId }) { state.items[i].delivery = delivery }
        }
        persist()
    }

    /// Seals and posts one message until the cloud answers. `recipientsChanged` re-seals to the directory it sends back,
    /// `staleEpoch` re-reads the contact; neither is a state the person sees.
    func transmit(_ msgId: String, contactId: String) async {
        guard !sending.contains(msgId) else { return }
        sending.insert(msgId)
        defer { sending.remove(msgId) }
        var round = 0
        var tries = 0
        var directory: ContactDirectory?
        while let item = state(contactId).items.first(where: { $0.id == msgId }), let contact = contact(contactId) {
            if round > 4 { return setDelivery(.failed, msgId, contactId) }
            if let delivery = await sendThroughComputer(item, contactId: contactId) { return setDelivery(delivery, msgId, contactId) }
            directory = directory ?? contact.directory
            guard let dir = directory else { return setDelivery(.failed, msgId, contactId) }
            do {
                let message = try sealer.seal(text: item.text, ts: item.at, contactId: contactId, epoch: contact.epoch, msgId: msgId, directory: dir)
                let answer = try await cloud.sendPersonChat(contactId, message)
                switch answer.status {
                case .ok, .duplicate:
                    return setDelivery(.sent, msgId, contactId)
                case .contactEnded:
                    setDelivery(.failedRemoved, msgId, contactId)
                    return await loadContacts()
                case .staleEpoch:
                    await loadContacts()
                    directory = nil
                case .recipientsChanged:
                    guard let fresh = answer.directory else { return setDelivery(.failed, msgId, contactId) }
                    directory = fresh
                case .unknown:
                    return setDelivery(.failed, msgId, contactId)
                }
                round += 1
            } catch let error as CloudError where !error.isTransient {
                return setDelivery(.failed, msgId, contactId)
            } catch is PersonChatCodec.Failure {
                return setDelivery(.failed, msgId, contactId)
            } catch is PersonChatCrypto.Failure {
                return setDelivery(.failed, msgId, contactId)
            } catch let error as URLError where Self.isOffline(error) {
                // No network: waits here until it is back, while the app is open.
                return setDelivery(.waiting, msgId, contactId)
            } catch {
                tries += 1
                guard tries < Self.retryDelays.count else { return setDelivery(.failed, msgId, contactId) }
                await pause(Self.retryDelays[tries])
            }
        }
    }

    static func isOffline(_ error: URLError) -> Bool {
        error.code == .notConnectedToInternet || error.code == .networkConnectionLost || error.code == .dataNotAllowed
    }

    // MARK: remove and undo (Kai)

    /// Remove: ends the contact at the epoch this phone saw. Works while the computer sleeps; never queued.
    public func remove(_ contactId: String) async -> Bool {
        guard let contact = contact(contactId), contact.live else { return false }
        error = nil
        let name = PersonChatNames.display(contact)
        do {
            let answer = try await cloud.endContact(contactId, epoch: contact.epoch)
            switch answer.status {
            case .ok, .alreadyEnded:
                add(PersonChatItem(id: "end-\(contact.epoch)", contactId: contactId, kind: .removedByMe, text: name, at: nowMs, epoch: contact.epoch))
                persist()
                await loadContacts()
                return true
            default:
                error = "Something changed. Try again."
                await loadContacts()
                return false
            }
        } catch {
            self.error = "Couldn't remove \(PersonName.mention(name)). Check your connection and try again."
            return false
        }
    }

    /// Undo of a remove, from a native device: the chat reopens at the new epoch with its history.
    public func undo(_ contactId: String) async -> Bool {
        guard let contact = contact(contactId), !contact.live else { return false }
        error = nil
        let name = PersonChatNames.display(contact)
        do {
            let answer = try await cloud.undoEndContact(contactId, epoch: contact.epoch)
            switch answer.status {
            case .ok, .alreadyLive:
                add(PersonChatItem(id: "back-\(answer.epoch)", contactId: contactId, kind: .addedBackByMe, text: name, at: nowMs, epoch: answer.epoch))
                persist()
                await loadContacts()
                return true
            default:
                error = "Something changed. Try again."
                await loadContacts()
                return false
            }
        } catch {
            self.error = "Couldn't add \(PersonName.mention(name)) back. Check your connection and try again."
            return false
        }
    }

    // MARK: delete (the removed person's copy)

    /// Delete on a removed chat: gone from this phone, and the row leaves Crew until the contact is live again.
    public func deleteChat(_ contactId: String) {
        guard let contact = contact(contactId), !contact.live else { return }
        mutate(contactId) { state in
            state.items = []
            state.draft = ""
            state.hiddenAtEpoch = contact.epoch
        }
        persist()
    }
}
