import Foundation
import Testing
@testable import KithKit

@Test func anIdOrAnAddressIsNeverAName() {
    for text in [nil, "", "  ", "guest-1a2b3c", "p_9Xk-2", "ada@example.com"] {
        #expect(PersonName.usable(text) == nil)
        #expect(PersonName.shown(text) == "A guest")
    }
    // An older host sends the id as the name.
    #expect(PersonName.shown("robin", id: "robin") == "A guest")
    #expect(PersonName.shown(" Robin ", id: "robin") == "Robin")
    #expect(PersonName.usable("Guest Services") == "Guest Services")
}

@Test func theLookedUpNameComesFirstThenTheSentOne() {
    #expect(PersonName.shown("Robin Park", sent: "Old name") == "Robin Park")
    #expect(PersonName.shown(nil, sent: "Old name") == "Old name")
    #expect(PersonName.shown("p_1", sent: "guest-1a2b3c") == "A guest")
}

@Test func anAccountIsNamedByFirstAndLastElseUsername() {
    #expect(PersonName.account(first: "Ada", last: "Whitlock", username: "ada") == "Ada Whitlock")
    #expect(PersonName.account(first: nil, last: "", username: "ada") == "ada")
    #expect(PersonName.account(first: " ", last: nil, username: nil) == nil)
}

@Test func anAccountWhoseOnlyNameIsAnEmailAddressHasNone() {
    #expect(PersonName.account(first: "ada@example.com", last: nil, username: nil) == nil)
    #expect(PersonName.account(first: nil, last: nil, username: "ada@example.com") == nil)
    #expect(PersonName.account(first: "ada\u{FF20}example.com", last: nil, username: nil) == nil)
    // The username still names the account, as it does for the cloud.
    #expect(PersonName.account(first: "ada@example.com", last: nil, username: "ada") == "ada")
}

@Test func aTypedNameSplitsAtTheFirstSpace() {
    #expect(PersonName.split("Ada de Whitlock") == ("Ada", "de Whitlock"))
    #expect(PersonName.split("林書瑜") == ("林書瑜", nil))
}

@Test func theOwnersListNeverShowsAGeneratedId() throws {
    let person = try JSONDecoder().decode(HostPerson.self, from: Data(#"{"personId":"guest-1a2b3c","name":"guest-1a2b3c","typedName":"Robin"}"#.utf8))
    #expect(person.name == "A guest" && person.typedName == "Robin")
    let typed = try JSONDecoder().decode(HostPerson.self, from: Data(#"{"personId":"sam","name":"sam"}"#.utf8))
    #expect(typed.name == "sam" && typed.typedName == nil)
}

@Test func aRoomsSubtitleNamesAMemberWithNoNameAsAGuest() {
    let members = [HostContract.MyRoomMember(name: "Rowan", owner: true, you: false),
                   HostContract.MyRoomMember(name: "guest-1a2b3c", owner: false, you: false, key: "k3y"),
                   HostContract.MyRoomMember(name: "Ada", owner: false, you: true)]
    #expect(MemberGroupLogic.subtitle(owner: "Rowan", agents: [], members: members) == "Rowan, A guest")
}

@Test func theNameStepSaysWhoSeesTheName() {
    #expect(NameStepWords.subtitle(owner: "Rowan", room: "Spring menu", photos: true) == "Everyone in Spring menu sees your name and photo.")
    #expect(NameStepWords.subtitle(owner: "Rowan", room: "Spring menu", photos: false) == "Everyone in Spring menu sees your name.")
    #expect(NameStepWords.email(owner: "Rowan") == "Rowan also sees your email. Nobody else here does.")
    #expect(NameStepWords.subtitle(owner: "Rowan", room: nil, photos: true) == "Rowan sees your name.")
    #expect(NameStepWords.subtitle(owner: "Rowan", room: nil, photos: false) == "Rowan sees your name.")
    #expect(NameStepWords.subtitle(owner: nil, room: nil, photos: true) == "The people you chat with see your name.")
    #expect(NameStepWords.subtitle(owner: nil, room: nil, photos: false) == "The people you chat with see your name.")
    #expect(NameStepWords.join(room: nil) == "Join")
}

@Test func aSkippedNameQuestionStaysSkippedForThatAccountOnly() {
    let suite = "PersonNameTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let account = "user_\(UUID().uuidString)"
    SharedStore.Context(accountID: account, suite: suite).nameAskSkipped = true
    // A new instance reads it, as after a restart; signing out keeps it.
    #expect(SharedStore.Context(accountID: account, suite: suite).nameAskSkipped)
    SharedStore.Context(accountID: account, suite: suite).erase()
    #expect(SharedStore.Context(accountID: account, suite: suite).nameAskSkipped)
    #expect(!SharedStore.Context(accountID: account + "b", suite: suite).nameAskSkipped)
}

@Test func aStandInReadsAsThisPersonInsideASentence() {
    for none in ["", "A guest", "No name yet"] {
        #expect(PersonName.mention(none) == "this person")
        #expect(PersonName.sentence(none) == "This person")
    }
    #expect(PersonName.sentence("this person") == "This person")
    #expect(PersonName.mention("Ines") == "Ines" && PersonName.sentence("The owner") == "The owner")
}
