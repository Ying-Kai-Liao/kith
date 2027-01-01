import Foundation
import Testing
@testable import KithKit

/// The delete question's words and what an answer means, as in the Mac app's delete-account.test.ts.
@Suite struct AccountDeletionTests {
    private let nobody = DeletePreview(macs: [], sharers: [], people: [], bots: [])
    private func person(_ name: String?) -> DeletePerson { DeletePerson(userId: "user_\(name ?? "x")", name: name) }

    private func question(_ preview: DeletePreview?, macs: [String] = [], shared: Bool = false,
                          linked: [LinkedPerson] = [], allChats: Bool = true) -> DeleteQuestion {
        DeleteQuestion(preview: preview, macs: macs, shared: shared, linked: linked, allChats: allChats)
    }

    @Test func namesWhatGoesWhoLosesAccessAndWhatStays() {
        let plain = question(nobody)
        #expect(plain.goes == ["Your name, email and photo, and your chats with people."])
        #expect(plain.loses == nil)
        #expect(plain.stays == ["Messages you sent, for the people who got them."])

        let owner = question(
            DeletePreview(macs: ["Studio Mac"], sharers: [person("Rowan Pike")], people: [person("Ines Duarte"), person("Callum Bright")], bots: []),
            linked: [LinkedPerson(name: "Callum Bright", chats: ["telegram"])])
        #expect(Array(owner.goes.dropFirst()) == ["Your access to Rowan Pike’s agents and groups.", "Reaching Studio Mac from your phone and the web."])
        #expect(owner.loses?.text == "Ines Duarte and Callum Bright lose access to your agents and groups in Kith.")
        #expect(Array(owner.stays.prefix(2)) == ["Your agents, their chats and your files, on Studio Mac.", "Callum Bright can still use your agents in Telegram."])
    }

    @Test func namesThatAreNotKnownAreLeftOutNeverTheLine() {
        let everyone = "Everyone you invited loses access to your agents and groups in Kith."
        #expect(question(DeletePreview(macs: [], sharers: [], people: [person("Ines"), person(nil)], bots: [])).loses?.text == everyone)
        let offline = question(nil, macs: ["Studio Mac"], shared: true, allChats: false)
        #expect(offline.loses?.text == everyone)
        #expect(offline.goes[1] == "Your access to agents and groups shared with you.")
        #expect(offline.stays[1] == "Anyone who linked Telegram, Discord or Slack can still use your agents there.")
    }

    @Test func aLostAnswerIsNeverAFailureAlsoOnTheTriesAfterIt() {
        func outcome(_ error: any Error, unsureBefore: Bool = false) -> DeleteOutcome {
            DeleteOutcome.of(.failure(error), unsureBefore: unsureBefore)
        }
        let refused = CloudError(status: 500, code: "internal")
        #expect(DeleteOutcome.of(.success(AccountDeleted(deleted: true)), unsureBefore: false) == .deleted(appleLeft: false))
        #expect(outcome(CloudError(status: 403, code: "accountDeleted"), unsureBefore: true) == .deleted(appleLeft: false))
        #expect(outcome(refused) == .failed(offline: false))
        #expect(outcome(URLError(.notConnectedToInternet)) == .failed(offline: true))
        #expect(outcome(DeleteNotSent(URLError(.timedOut))) == .failed(offline: true))
        for lost in [URLError(.timedOut), URLError(.networkConnectionLost)] as [any Error] { #expect(outcome(lost) == .unsure) }
        #expect(outcome(CloudError(status: 504, code: "deleteUnsure")) == .unsure)
        #expect(outcome(CloudError(status: 502, code: "http502")) == .unsure)
        for later in [refused, URLError(.notConnectedToInternet), DeleteNotSent(URLError(.timedOut))] as [any Error] {
            #expect(outcome(later, unsureBefore: true) == .unsure)
        }
    }

    @Test func theResultLine() {
        let done = DeleteOutcome.deleted(appleLeft: false)
        #expect(done.words(macs: [], left: nil) == "Your account is deleted. You’re signed out on all your devices.")
        #expect(done.words(macs: ["Studio Mac"], left: "ines@example.com")
            == "Your account is deleted. Your agents and chats are still on Studio Mac. You’re now using ines@example.com.")
        #expect(DeleteOutcome.deleted(appleLeft: true).words(macs: [], left: nil).hasSuffix("your name, Sign in with Apple, and remove Kith."))
        #expect(DeleteOutcome.failed(offline: true).words(macs: [], left: nil).hasPrefix("Couldn’t delete your account. No connection. Nothing was deleted"))
    }
}
