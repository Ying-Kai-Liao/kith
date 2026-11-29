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

@Test func aPersonWithoutAnAccountFallsBackToTheNameButNeverToSomeone() {
    let contacts = [contact("c1", user: "user_j", name: "Jasmine"), contact("c2", user: "user_x")]
    #expect(PersonChatMatch.contact(for: HostPerson(personId: "j", name: "jasmine"), in: contacts)?.contactId == "c1")
    #expect(PersonChatMatch.contact(for: HostPerson(personId: "s", name: "Someone"), in: contacts) == nil)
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
