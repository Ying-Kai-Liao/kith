import Foundation
import Testing
@testable import KithKit

@Test func theOwnerNameComesFromTheRoomThenTheInviterThenTheComputer() {
    #expect(InviteeCrew.owner(roomOwner: "Kai", inviter: "K", computerName: "Mac") == "Kai")
    #expect(InviteeCrew.owner(roomOwner: " ", inviter: "Kai", computerName: "Mac") == "Kai")
    #expect(InviteeCrew.owner(roomOwner: nil, inviter: nil, computerName: "Studio Mac") == "Studio Mac")
    #expect(InviteeCrew.ownerName(roomOwner: nil, inviter: " ") == nil)
    #expect(InviteeCrew.ownerName(roomOwner: nil, inviter: "Kai") == "Kai")
}

@Test func aSharedAgentSaysWhatThePersonCanDo() {
    #expect(InviteeCrew.subtitle(owner: "Kai", role: .member) == "From Kai · can work")
    #expect(InviteeCrew.subtitle(owner: "Kai", role: .guest) == "From Kai · can ask")
    // An older host sends no role per agent.
    #expect(InviteeCrew.subtitle(owner: "Kai", role: nil) == "From Kai")
}

@Test func theHintSaysWhoSharedOrThatNothingIs() {
    #expect(InviteeCrew.hint(owner: "Kai", sharedAgents: 5) == "Agents Kai shared with you · you have none of your own yet")
    #expect(InviteeCrew.hint(owner: "Kai", sharedAgents: 0) == "Kai hasn't shared an agent with you yet")
}

@Test func theYouLineNamesTheOwnersKith() {
    #expect(InviteeCrew.kithLine(owner: "Kai") == "In Kai's Kith")
    #expect(InviteeCrew.possessive("James") == "James'")
}

@Test func thePeopleChipShowsForTheInviterWithoutAPeopleStore() {
    #expect(InviteeCrew.showsPeopleChip(ownsComputer: false, peopleAvailable: false, hasInviterChat: true))
    #expect(!InviteeCrew.showsPeopleChip(ownsComputer: false, peopleAvailable: false, hasInviterChat: false))
    #expect(InviteeCrew.showsPeopleChip(ownsComputer: true, peopleAvailable: true, hasInviterChat: false))
    #expect(!InviteeCrew.showsPeopleChip(ownsComputer: true, peopleAvailable: false, hasInviterChat: false))
}

@Test func theInviterIsPinnedUntilUnpinnedAndStaysUnpinned() {
    var unpinned = InviteeCrew.parse("")
    #expect(InviteeCrew.isPinned(contactId: "c1", byDefault: true, unpinned: unpinned))
    unpinned.insert("c1")
    #expect(!InviteeCrew.isPinned(contactId: "c1", byDefault: true, unpinned: InviteeCrew.parse(InviteeCrew.store(unpinned))))
    #expect(!InviteeCrew.isPinned(contactId: "c2", byDefault: false, unpinned: []))
}
