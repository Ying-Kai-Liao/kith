import Foundation
import KithKit
import Testing
@testable import KithUI

private let mineCode = "KaiCode0000000000000AA"
private let benCode = "BenCode0000000000000BB"
private let goneCode = "GoneCode000000000000CC"

private final class FakePeopleCloud: PeopleCodesCloud, @unchecked Sendable {
    var calls: [String] = []
    var resetTo = "NewCode000000000000DDD"
    var failAdd: Error?
    var failMine = false

    func myCode() async throws -> MyCode {
        calls.append("mine")
        if failMine { throw CloudError(status: 500, code: "down") }
        return MyCode(code: mineCode, link: "https://kithbot.app/p/\(mineCode)")
    }
    func resetMyCode() async throws -> MyCode {
        calls.append("reset")
        return MyCode(code: resetTo, link: "https://kithbot.app/p/\(resetTo)")
    }
    func lookupCode(_ code: String) async throws -> CodeOwner {
        calls.append("lookup \(code)")
        if code == benCode { return CodeOwner(userId: "user_ben", name: "Ben") }
        throw CloudError(status: 404, code: "notFound")
    }
    func addContact(code: String, via: ContactAddVia) async throws -> Contact {
        calls.append("add \(code) \(via.rawValue)")
        if let failAdd { throw failAdd }
        return Contact(contactId: "ct_ben", other: ContactPerson(userId: "user_ben", name: "Ben"), role: .inviter, epoch: 1, base: 1, live: true)
    }
}

@MainActor
private func model(_ cloud: FakePeopleCloud, opened: Opened = Opened()) -> AddPeopleModel {
    AddPeopleModel(cloud: cloud, myUserId: "user_kai", myName: "Kai", chats: nil) { opened.ids.append($0) }
}

@MainActor private final class Opened { var ids: [String] = [] }

private let ben = AddPeopleModel.Person(userId: "user_ben", name: "Ben")

@MainActor @Test func aScanAddsAtOnceViaScan() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.open(code: benCode, via: .scan)
    #expect(m.phase == .added(ben, contactId: "ct_ben"))
    #expect(cloud.calls.contains("add \(benCode) scan"))
}

@MainActor @Test func aLinkAsksFirstAndAddsOnlyOnConfirm() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.open(code: benCode, via: .link)
    #expect(m.phase == .confirm(ben))
    #expect(!cloud.calls.contains { $0.hasPrefix("add") })
    await m.confirm()
    #expect(m.phase == .added(ben, contactId: "ct_ben"))
    #expect(cloud.calls.filter { $0.hasPrefix("add") } == ["add \(benCode) link"])
    #expect(m.addedVia == .link)
}

@MainActor @Test func cancellingTheConfirmAddsNothing() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.open(code: benCode, via: .link)
    m.dismissResult()
    #expect(m.phase == .idle)
    await m.confirm()
    #expect(!cloud.calls.contains { $0.hasPrefix("add") })
}

@MainActor @Test func aSecondTapOnAddAddsOnce() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.open(code: benCode, via: .link)
    async let first: Void = m.confirm()
    async let second: Void = m.confirm()
    _ = await (first, second)
    #expect(cloud.calls.filter { $0.hasPrefix("add") }.count == 1)
}

@MainActor @Test func anUnknownResetOrRemovedCodeIsOneNeutralLine() async {
    let m = model(FakePeopleCloud())
    await m.open(code: goneCode, via: .scan)
    #expect(m.phase == .line(AddPeopleModel.notFoundLine))
    await m.open(code: "short", via: .link)
    #expect(m.phase == .line(AddPeopleModel.notFoundLine))
}

@MainActor @Test func aRemovedPairOnAddIsTheSameLine() async {
    let cloud = FakePeopleCloud()
    cloud.failAdd = CloudError(status: 404, code: "notFound")
    let m = model(cloud)
    await m.open(code: benCode, via: .scan)
    #expect(m.phase == .line(AddPeopleModel.notFoundLine))
}

@MainActor @Test func aNetworkFailureIsAFailureLineNotNotFound() async {
    let cloud = FakePeopleCloud()
    cloud.failAdd = URLError(.notConnectedToInternet)
    let m = model(cloud)
    await m.open(code: benCode, via: .scan)
    #expect(m.phase == .line(AddPeopleModel.failedLine))
}

@MainActor @Test func theOwnCodeIsHandledLocally() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.open(code: mineCode, via: .scan)
    #expect(m.phase == .line(AddPeopleModel.ownCodeLine))
    #expect(!cloud.calls.contains { $0.hasPrefix("lookup") })
}

@MainActor @Test func aScannedQRThatIsNotAKithCodeIsOneLine() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.scanned("https://example.com/")
    #expect(m.phase == .line(AddPeopleModel.notKithLine))
    await m.scanned("https://kithbot.app/p/\(benCode)")
    #expect(m.phase == .added(ben, contactId: "ct_ben"))
}

@MainActor @Test func resetRedrawsTheCodeAndTwiceIsFine() async {
    let cloud = FakePeopleCloud()
    let m = model(cloud)
    await m.loadMine()
    #expect(m.mine?.code == mineCode)
    await m.reset()
    #expect(m.mine?.code == cloud.resetTo)
    await m.reset()
    #expect(cloud.calls.filter { $0 == "reset" }.count == 2)
}

@MainActor @Test func theChatOpensFromTheAddedCard() async {
    let opened = Opened()
    let m = model(FakePeopleCloud(), opened: opened)
    await m.open(code: benCode, via: .scan)
    m.openAddedChat()
    #expect(opened.ids == ["ct_ben"])
}

// MARK: the cached code

private func freshSuite() -> String { "AddPeopleTests.\(UUID().uuidString)" }

@MainActor private func cachedModel(_ cloud: FakePeopleCloud, _ store: SharedStore.Context) -> AddPeopleModel {
    AddPeopleModel(cloud: cloud, myUserId: "user_kai", myName: "Kai", chats: nil, store: store) { _ in }
}

private func kaiCode() -> MyCode { MyCode(code: mineCode, link: "https://kithbot.app/p/\(mineCode)") }

@MainActor @Test func aCachedCodeShowsBeforeTheCloudAnswers() {
    let store = SharedStore.Context(accountID: "user_kai", suite: freshSuite())
    store.myCode = kaiCode()
    #expect(cachedModel(FakePeopleCloud(), store).mine?.code == mineCode)
}

@MainActor @Test func aRefreshReplacesAChangedCodeAndTheCache() async {
    let store = SharedStore.Context(accountID: "user_kai", suite: freshSuite())
    store.myCode = MyCode(code: "OldCode000000000000EEE", link: "https://kithbot.app/p/OldCode000000000000EEE")
    let m = cachedModel(FakePeopleCloud(), store)
    await m.loadMine()
    #expect(m.mine?.code == mineCode)
    #expect(store.myCode?.code == mineCode)
}

@MainActor @Test func aFailedRefreshKeepsTheCachedCode() async {
    let store = SharedStore.Context(accountID: "user_kai", suite: freshSuite())
    store.myCode = kaiCode()
    let cloud = FakePeopleCloud()
    cloud.failMine = true
    let m = cachedModel(cloud, store)
    await m.loadMine()
    #expect(m.mine?.code == mineCode)
    #expect(!m.mineFailed)
}

@MainActor @Test func resetWritesTheNewCodeToTheCache() async {
    let store = SharedStore.Context(accountID: "user_kai", suite: freshSuite())
    let cloud = FakePeopleCloud()
    await cachedModel(cloud, store).reset()
    #expect(store.myCode?.code == cloud.resetTo)
}

@MainActor @Test func anotherAccountGetsNoCachedCode() {
    let suite = freshSuite()
    SharedStore.Context(accountID: "user_kai", suite: suite).myCode = kaiCode()
    #expect(cachedModel(FakePeopleCloud(), SharedStore.Context(accountID: "user_ben", suite: suite)).mine == nil)
}
