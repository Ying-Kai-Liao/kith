import KithKit
import Foundation

/// An invite to hand to the person the owner just let in: shown once in the share sheet, then gone.
public struct RoomInviteShare: Identifiable, Equatable {
    public let id = UUID()
    public let invite: CreatedInvite
    public let name: String
}

/// How the host took her ask: waiting for the owner, the same name was waiting already, or why not.
public enum RoomInviteSent: Equatable {
    case asked, alreadyAsked
    case refused(String)
}

/// A person's proposal to let someone into a group, and the owner's answer to it (host `chat/room_invite.rs`).
extension BotStore {
    /// Her + sheet's Send.
    public func proposeRoomInvite(name: String, contact: String, in room: String) async -> RoomInviteSent {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let contact = contact.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            let client = try await ready()
            let res = try await client.proposeRoomInvite(room: room, name: name, contact: contact.isEmpty ? nil : contact)
            roomInvitesAsked[room, default: []].insert(RoomInviteLogic.key(name))
            return res.repeat ? .alreadyAsked : .asked
        } catch {
            return .refused(RoomInviteLogic.refusal(error, owner: groupOwner(room)))
        }
    }

    /// The owner's answer to a room-invite card (Feed or room). "Let them in" with a link opens the share sheet; a known person
    /// is seated and the card just closes; a card answered already (another device, a second tap) shows as answered.
    func answerRoomInvite(_ entry: Entry, option: String, fromFeed: Bool) {
        guard !roomInviteAnswering.contains(entry.id) else { return }
        roomInviteAnswering.insert(entry.id)
        Motion.animate { answering[entry.id] = option }
        let name = entry.data.roomInvite?.name ?? ""
        Task {
            defer {
                roomInviteAnswering.remove(entry.id)
                Motion.animate { answering[entry.id] = nil }
            }
            do {
                // No replay: a second send would find the card closed, and the link would be lost.
                let answer = try await withLink { try await $0.answerRoomInvite(entryId: entry.id, optionId: option) }
                if case let .share(invite, shown) = RoomInviteLogic.outcome(of: answer, name: name) {
                    roomInviteShare = RoomInviteShare(invite: invite, name: shown)
                }
                if fromFeed { await feed.loadAsks() }
            } catch {
                if fromFeed, isOwner { await feed.loadAsks() }
                // The card closed under him (answered on another device): the card goes, no error.
                if MemberGroupLogic.isAnsweredRefusal(error) { return }
                lastError = error.localizedDescription
            }
        }
    }
}
