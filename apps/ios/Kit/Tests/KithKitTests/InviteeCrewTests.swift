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

private func pinned(_ id: String, invitedMe: Bool = true, ownsComputer: Bool = false,
                    yes: Set<String> = [], no: Set<String> = []) -> Bool {
    InviteeCrew.isPinned(contactId: id, byDefault: InviteeCrew.pinnedByDefault(invitedMe: invitedMe, ownsComputer: ownsComputer),
                         pinned: yes, unpinned: no)
}

@Test func theInviterIsPinnedByDefaultOnlyForSomeoneWithNoComputer() {
    #expect(pinned("c1"))
    #expect(!pinned("c1", ownsComputer: true))
    #expect(!pinned("c2", invitedMe: false))
}

@Test func aSavedUnpinStaysAndAnOwnersPinHolds() {
    // What an older build saved.
    #expect(!pinned("c1", no: InviteeCrew.parse("c1")))
    #expect(pinned("c1", ownsComputer: true, yes: ["c1"]))
    #expect(pinned("c1", yes: ["c1"], no: ["c1"]))
}

@Test func pinAndUnpinLeaveTheIdInOneSet() {
    var yes: Set<String> = [], no: Set<String> = ["c1"]
    for on in [true, false, true] {
        InviteeCrew.setPinned(on, contactId: "c1", pinned: &yes, unpinned: &no)
        #expect(yes.contains("c1") == on && no.contains("c1") == !on)
        #expect(pinned("c1", yes: InviteeCrew.parse(InviteeCrew.store(yes)), no: InviteeCrew.parse(InviteeCrew.store(no))) == on)
    }
}
