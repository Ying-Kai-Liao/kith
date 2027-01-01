import Foundation
import KithKit
import Testing
@testable import KithUI

/// The delete's steps: nothing is sent when Apple's sheet is closed, the account leaves the phone only once it is known
/// to be deleted, and a lost answer stays unsure until something shows the account is gone.
@MainActor
@Suite struct AccountDeletionFlowTests {
    @MainActor private final class Fake {
        var answers: [Result<AccountDeleted, any Error>] = []
        var codes: [String?] = []
        var held = true
        var forgot = 0

        var steps: AccountDeletionSteps {
            AccountDeletionSteps(
                preview: { DeletePreview(macs: ["Studio Mac"], sharers: [], people: [], bots: []) },
                linked: { ([], true) },
                delete: { code in
                    self.codes.append(code)
                    return try self.answers.removeFirst().get()
                },
                stillHeld: { self.held },
                forget: {
                    self.forgot += 1
                    return nil
                })
        }
    }

    private func asked(_ fake: Fake) async -> AccountDeletion {
        let model = AccountDeletion(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        await model.ask(userID: "user_1", macs: [], shared: false, steps: fake.steps)
        return model
    }

    @Test func closingApplesSheetDeletesNothingAndReturnsToTheQuestion() async {
        let fake = Fake()
        let model = await asked(fake)
        let question = model.phase
        await model.delete(apple: { .cancelled })
        #expect(model.phase == question)
        #expect(fake.codes.isEmpty)
    }

    @Test func aDeletedAccountLeavesThePhoneAndSaysWhatStays() async {
        let fake = Fake()
        fake.answers = [.success(AccountDeleted(deleted: true, appleLeft: false))]
        let model = await asked(fake)
        await model.delete(apple: { .code("c_1") })
        #expect(fake.codes == ["c_1"])
        #expect(fake.forgot == 1)
        #expect(model.phase == .done("Your account is deleted. Your agents and chats are still on Studio Mac."))
    }

    @Test func aRefusalLeavesTheAccountOnThePhone() async {
        let fake = Fake()
        fake.answers = [.failure(CloudError(status: 500, code: "internal"))]
        let model = await asked(fake)
        await model.delete(apple: { .none })
        guard case .failed = model.phase else {
            Issue.record("expected failed, got \(String(describing: model.phase))")
            return
        }
        #expect(fake.forgot == 0)
    }

    @Test func aLostAnswerStaysUnsureUntilTheAccountIsGone() async {
        let fake = Fake()
        fake.answers = [.failure(URLError(.timedOut)), .failure(DeleteNotSent(URLError(.timedOut))), .failure(DeleteNotSent(URLError(.timedOut)))]
        let model = await asked(fake)
        await model.delete(apple: { .none })
        await model.delete(apple: { .none })
        guard case .unsure = model.phase else {
            Issue.record("expected unsure, got \(String(describing: model.phase))")
            return
        }
        #expect(fake.forgot == 0)
        fake.held = false
        await model.delete(apple: { .none })
        #expect(fake.forgot == 1)
    }

    @Test func aLostAnswerIsRememberedAfterTheCardClosesAndTheAppRestarts() async {
        let defaults = UserDefaults(suiteName: UUID().uuidString)!
        let fake = Fake()
        let offline = DeleteNotSent(URLError(.notConnectedToInternet))
        fake.answers = [.failure(URLError(.timedOut)), .failure(offline), .failure(offline), .failure(offline)]
        func tryAgain(_ model: AccountDeletion, _ userID: String) async -> AccountDeletion.Phase? {
            await model.ask(userID: userID, macs: [], shared: false, steps: fake.steps)
            await model.delete(apple: { .none })
            defer { model.close() }
            return model.phase
        }
        let unsure = AccountDeletion.Phase.unsure(DeleteOutcome.unsure.words(macs: [], left: nil))
        let model = AccountDeletion(defaults: defaults)
        let first = await tryAgain(model, "user_1")
        let reopened = await tryAgain(model, "user_1")
        let restarted = AccountDeletion(defaults: defaults)
        let afterRestart = await tryAgain(restarted, "user_1")
        #expect([first, reopened, afterRestart] == [unsure, unsure, unsure])
        // Another account's delete never left the phone, and says so.
        let other = await tryAgain(restarted, "user_2")
        #expect(other == .failed(DeleteOutcome.failed(offline: true).words(macs: [], left: nil)))
    }

    @Test func aCloudWithoutTheRouteOffersNoRow() async {
        let model = AccountDeletion(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        await model.check(cloud: "https://old.example") { throw CloudError(status: 404, code: "notFound") }
        #expect(!model.offering.contains("https://old.example"))
        await model.check(cloud: "https://new.example") { DeletePreview(macs: [], sharers: [], people: [], bots: []) }
        await model.check(cloud: "https://new.example") { throw URLError(.notConnectedToInternet) }
        #expect(model.offering.contains("https://new.example"))
    }
}
