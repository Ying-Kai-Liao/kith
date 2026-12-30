import Foundation
import KithKit
import Testing
@testable import KithUI

private func contact(_ id: String, user: String, name: String? = nil, role: ContactRole = .inviter, live: Bool = true) -> Contact {
    Contact(contactId: id, other: ContactPerson(userId: user, name: name), role: role, epoch: 1, base: 1, live: live)
}

@Test func hostPersonDecodesTheCloudAccountAndOldHostsWithoutIt() throws {
    let with = try JSONDecoder().decode(HostPerson.self, from: Data(#"{"personId":"bill","name":"Bill","userId":"user_b"}"#.utf8))
    let without = try JSONDecoder().decode(HostPerson.self, from: Data(#"{"personId":"bill","name":"Bill","userId":null}"#.utf8))
    let old = try JSONDecoder().decode(HostPerson.self, from: Data(#"{"personId":"bill","name":"Bill"}"#.utf8))
    #expect(with.userId == "user_b" && without.userId == nil && old.userId == nil)
}

@Test func anAccountIdLinksAContactWhoseNameIsMissing() {
    let bill = HostPerson(personId: "bill", name: "Bill", joined: true, userId: "user_b")
    let contacts = [contact("c1", user: "user_a"), contact("c2", user: "user_b")]
    #expect(PersonChatMatch.contact(for: bill, in: contacts)?.contactId == "c2")
    #expect(PersonChatMatch.unmatched(contacts, people: [bill]).map(\.contactId) == ["c1"])
    #expect(PersonChatNames.display(contacts[1], person: bill) == "Bill")
}

@Test func twoPeopleNamedAlanNeverCrossLink() {
    let a1 = HostPerson(personId: "alan", name: "Alan", joined: true, userId: "user_1")
    let a2 = HostPerson(personId: "alan-2", name: "Alan", joined: true, userId: "user_2")
    let contacts = [contact("c1", user: "user_1", name: "Alan"), contact("c2", user: "user_2", name: "Alan")]
    #expect(PersonChatMatch.contact(for: a1, in: contacts)?.contactId == "c1")
    #expect(PersonChatMatch.contact(for: a2, in: contacts)?.contactId == "c2")
    // Without accounts the name is ambiguous, so neither links.
    let n1 = HostPerson(personId: "alan", name: "Alan"), n2 = HostPerson(personId: "alan-2", name: "Alan")
    #expect(PersonChatMatch.contact(for: n1, in: contacts) == nil && PersonChatMatch.contact(for: n2, in: contacts) == nil)
}

@Test func aPersonWithoutAnAccountFallsBackToTheNameButNeverToTheFallback() {
    let contacts = [contact("c1", user: "user_j", name: "Jasmine"), contact("c2", user: "user_x")]
    #expect(PersonChatMatch.contact(for: HostPerson(personId: "j", name: "jasmine"), in: contacts)?.contactId == "c1")
    #expect(PersonChatMatch.contact(for: HostPerson(personId: "s", name: "A guest"), in: contacts) == nil)
    #expect(PersonChatMatch.contact(for: HostPerson(personId: "s", name: "No name yet"), in: contacts) == nil)
}

@Test func aDeletedAccountReadsAsOneAndAnAddressIsNeverAName() {
    var gone = contact("c1", user: "user_g", live: false)
    gone.endedBy = .system
    #expect(PersonChatNames.display(gone) == "Deleted account")
    #expect(PersonChatNames.display(contact("c2", user: "user_x", name: "ada@example.com")) == "No name yet")
    // A computer that knows no name of its own never hides the contact's.
    let nameless = HostPerson(personId: "guest-1a2b3c", name: "A guest")
    #expect(PersonChatNames.display(contact("c3", user: "user_r", name: "Robin Park"), person: nameless) == "Robin Park")
}

private func seen(_ at: Int64) -> [HostPersonDevice] {
    [try! JSONDecoder().decode(HostPersonDevice.self, from: Data("{\"key\":\"d\",\"lastSeenAt\":\(at)}".utf8))]
}

@Test func theSamePersonOnTwoComputersIsOneRow() {
    let old = CrewPerson(computerId: "m1", person: HostPerson(personId: "bill", name: "Bill", joined: true, devices: seen(100), userId: "user_b"))
    let new = CrewPerson(computerId: "m2", person: HostPerson(personId: "bill", name: "Bill", joined: true, devices: seen(900), userId: "user_b"))
    let other = CrewPerson(computerId: "m1", person: HostPerson(personId: "cy", name: "Cy", joined: true, userId: "user_c"))
    #expect(PersonChatMatch.distinct([old, other, new], contacts: []).map(\.id) == [other.id, new.id])
}

@Test func twoAlansStayTwoRowsAndNoContactPeopleStay() {
    let a1 = CrewPerson(computerId: "m1", person: HostPerson(personId: "alan", name: "Alan", joined: true, userId: "user_1"))
    let a2 = CrewPerson(computerId: "m1", person: HostPerson(personId: "alan-2", name: "Alan", joined: true, userId: "user_2"))
    let none1 = CrewPerson(computerId: "m1", person: HostPerson(personId: "x", name: "Sam", joined: true))
    let none2 = CrewPerson(computerId: "m1", person: HostPerson(personId: "y", name: "Sam", joined: true))
    #expect(PersonChatMatch.distinct([a1, a2, none1, none2], contacts: []).count == 4)
}

@Test func peopleWithoutAnAccountThatClaimOneContactAreOneRow() {
    let contacts = [contact("c1", user: "user_j", name: "Jasmine")]
    let a = CrewPerson(computerId: "m1", person: HostPerson(personId: "j", name: "Jasmine", joined: true, devices: seen(5)))
    let b = CrewPerson(computerId: "m2", person: HostPerson(personId: "jas", name: "jasmine", joined: true, devices: seen(9)))
    #expect(PersonChatMatch.distinct([a, b], contacts: contacts).map(\.id) == [b.id])
}

@Test func aLiveContactBeatsAnEndedOneOfTheSameAccount() {
    let bill = HostPerson(personId: "bill", name: "Bill", joined: true, userId: "user_b")
    let contacts = [contact("old", user: "user_b", live: false), contact("new", user: "user_b")]
    #expect(PersonChatMatch.contact(for: bill, in: contacts)?.contactId == "new")
    #expect(PersonChatMatch.contact(for: bill, in: contacts.reversed())?.contactId == "new")
}

@Test func aSecondContactOfTheSameAccountIsNotAnotherRow() {
    let bill = HostPerson(personId: "bill", name: "Bill", joined: true, userId: "user_b")
    let contacts = [contact("c1", user: "user_b"), contact("c2", user: "user_b", live: false)]
    #expect(PersonChatMatch.unmatched(contacts, people: [bill]).isEmpty)
}

@Test func theInvitedPersonsOwnerChatStaysUnmatched() {
    let owner = contact("c1", user: "user_k", role: .invitee)
    #expect(PersonChatMatch.unmatched([owner], people: []).map(\.contactId) == ["c1"])
}

@Test func anEndedContactNobodyWroteToGetsNoRow() {
    func row(removed: Bool, hasMessages: Bool) -> PersonChatRow {
        PersonChatRow(contactId: "c", name: "Someone", line: "", failed: false, at: 0, unread: 0, removed: removed, pinned: false, hasMessages: hasMessages)
    }
    #expect(!row(removed: true, hasMessages: false).worthARow)
    #expect(row(removed: true, hasMessages: true).worthARow)
    #expect(row(removed: false, hasMessages: false).worthARow)
}

@MainActor @Test func anOfflineComputersRowIsIdle() throws {
    let store = BotStore(computer: randomComputer("Mac"), storage: context().0) { throw CancellationError() }
    defer { store.retire() }
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b1","name":"Bot","status":"needsInput","activity":"Editing"}"#.utf8))
    store.connection = .online
    #expect(CrewRows.status(bot, store: store) == "Editing")
    store.connection = .computerOffline(lastSeen: nil)
    let line = CrewRows.status(bot, store: store)
    #expect(line != "Editing" && !line.contains("Needs your approval") && !line.contains("Working"))
}

@MainActor @Test func aContactWithOnlyAnEmailHasNoName() {
    let other = ContactPerson(userId: "user_r", name: nil, email: "robin.park@example.com")
    let owner = Contact(contactId: "c", other: other, role: .invitee, epoch: 1, base: 0, live: true)
    #expect(PersonChatNames.display(owner) == "No name yet")
    // The one who invited: nil, so the computer's fallback wins and never "A guest".
    #expect(PersonChatNames.known(owner) == nil)
    #expect(InviteeCrew.owner(roomOwner: nil, inviter: PersonChatNames.known(owner), computerName: "Studio Mac") == "Studio Mac")
    #expect(InviteeCrew.ownerName(roomOwner: nil, inviter: PersonChatNames.known(owner)) == nil)
}

@Test func aPlaceholderIsNeverAContactsName() {
    let nameless = contact("c", user: "user_x")
    for stand in ["A guest", "No name yet"] {
        #expect(PersonChatNames.display(nameless, person: HostPerson(personId: "p", name: stand)) == "No name yet")
        #expect(PersonChatNames.known(contact("c", user: "user_x", name: stand)) == nil)
    }
}

@Test func aNamelessPersonReadsAsNoNameYetOnlyAsATitle() {
    let nameless = "No name yet"
    #expect(PersonChatWords.addedYou(nameless, via: "link") == "You were added as a contact · From your link")
    #expect(PersonChatWords.addedYou(nameless, via: "scan") == "You were added as a contact · From your code")
    #expect(PersonChatWords.addedYou("Ben", via: "link") == "Ben added you · From your link")
    #expect(PersonChatWords.addedYouBack(nameless) == "You were added back")
    #expect(PersonChatWords.addedYouBack("Ben") == "Ben added you back")
    #expect(PersonChatWords.bannerTitle(nameless) == "New chat")
    #expect(PersonChatWords.bannerTitle("Ben") == "Ben added you")
    #expect(PersonChatWords.youAdded(nameless, when: "now") == "You added this person · now")
    #expect(PersonChatWords.youAddedBack(nameless) == "You added this person back")
    #expect(PersonChatWords.youRemoved(nameless) == "You removed this person")
    #expect(PersonChatWords.removedYou(nameless) == "This person removed you")
    #expect(PersonChatWords.copyStays(nameless) == "This person's copy stays with this person.")
    #expect(PersonChatWords.message(nameless) == "Message this person")
    #expect(PersonChatWords.youRemoved("Ben") == "You removed Ben")
}

@Test func theFallbackTextNamesNobodyItCannot() {
    for none in [nil, "A guest", "No name yet", "ada@example.com"] {
        #expect(PersonChatWords.contactAddedText(myName: none) == "You were added as a contact")
    }
    #expect(PersonChatWords.contactAddedText(myName: "Ben") == "Ben added you")
}

@Test func aGroupsConfirmsSayThisPersonForANamelessOrAMissingOne() {
    for none in [nil, "A guest", "No name yet"] {
        #expect(RoomPeopleLogic.removeTitle(none, group: "Trip") == "Remove this person from Trip?")
        #expect(RoomPeopleLogic.removeMessage(none, group: "Trip")
            == "This person stops seeing Trip now. If you add this person again, this person sees only what's said from then on.")
        #expect(RoomPeopleLogic.cancelInviteTitle(none) == "Cancel this person's invite?")
        #expect(RoomPeopleLogic.cancelInviteMessage(none, group: "Trip") == "The link stops working. This person won't join Trip.")
    }
    #expect(RoomPeopleLogic.removeTitle("Ines", group: "Trip") == "Remove Ines from Trip?")
    #expect(RoomPeopleLogic.cancelInviteTitle("Ines") == "Cancel Ines's invite?")
}

@Test func theSharingWordsNeverPutAPlaceholderInASentence() {
    let nameless = "No name yet"
    let lines = [
        ShareWords.levelMeaning(.ask, owner: nameless), ShareWords.levelMeaning(.work, owner: nameless),
        OwnAccountWords.switchTitle(nameless), OwnAccountWords.privacy(person: nameless, agent: "coder", computer: "Mac"),
        OwnAccountWords.turnOffTitle(person: nameless, agent: "coder"), OwnAccountWords.turnOffMessage(person: nameless, agent: "coder", service: "Drive"),
        OwnAccountWords.chose(service: "Drive", person: nameless, agent: "coder"), OwnAccountWords.removedLine(owner: nameless, service: "Drive"),
        GuestRoutineWords.title(nameless), GuestRoutineWords.stopped(2, person: nameless), GuestRoutineWords.failedOff(nameless),
        GuestRoutineWords.stopTitle(person: nameless, agent: "coder"), GuestRoutineWords.stopMessage(.unknown, person: nameless, agent: "coder"),
    ]
    for line in lines { #expect(!line.contains(nameless) && line.lowercased().contains("this person"), "\(line)") }
    #expect(GuestRoutineWords.stopped(1, person: nameless) == "This person's routine is stopped. It goes on when you turn this on.")
    #expect(GuestRoutineWords.title("Ben") == "Routines for Ben")
}
