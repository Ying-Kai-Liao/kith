import Foundation
import Testing
@testable import KithKit

@Test func sharedTextWithALinkInsideYieldsThatLink() {
    #expect(SharedLink.firstURL(in: "Look at this https://example.com/a?b=1 it's good")?.absoluteString == "https://example.com/a?b=1")
    #expect(SharedLink.firstURL(in: "https://example.com")?.host() == "example.com")
    #expect(SharedLink.firstURL(in: "just words") == nil)
    // Only web links: an email address or a phone number is not a shared page.
    #expect(SharedLink.firstURL(in: "write to me@example.com or call 555 0100") == nil)
}

@Test func messageHasNoteThenTitleThenLink() {
    let link = URL(string: "https://example.com/post")!
    #expect(SharedLink.message(link: link, title: "A post", text: nil, note: "summarise this")
        == "summarise this\n\nA post\n\nhttps://example.com/post")
    #expect(SharedLink.message(link: link, title: nil, text: nil, note: nil) == "https://example.com/post")
    // Safari often passes the link itself as the shared text; a title that is the address says nothing.
    #expect(SharedLink.message(link: link, title: "https://example.com/post", text: "https://example.com/post", note: " ")
        == "https://example.com/post")
    // A caption that already holds the link isn't repeated beside it.
    #expect(SharedLink.message(link: link, title: nil, text: "Read https://example.com/post now", note: nil)
        == "https://example.com/post")
}

@Test func sharedTextWithoutALinkGoesThroughAsTyped() {
    #expect(SharedLink.message(link: nil, title: nil, text: "  remember the milk ", note: "todo") == "todo\n\nremember the milk")
}

@Test func sharesQueueInOrderAndClearOnlyWhatWasSent() {
    let suite = "share-inbox-\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let context = SharedStore.Context(accountID: "a", suite: suite)
    let ref = BotReference(accountId: "a", computerId: "mini", botId: "bot-1")
    let other = BotReference(accountId: "a", computerId: "mini", botId: "bot-2")
    let first = PendingShare(id: "1", target: ref, text: "https://example.com/1")
    let second = PendingShare(id: "2", target: other, text: "https://example.com/2")

    context.queueShare(first)
    context.queueShare(second)
    #expect(SharedStore.Context(accountID: "a", suite: suite).pendingShares.map(\.id) == ["1", "2"])
    #expect(context.lastShareTarget == other)

    context.clearShares(ids: ["1"])
    #expect(context.pendingShares.map(\.id) == ["2"])
    context.clearShares(ids: ["2"])
    #expect(context.pendingShares.isEmpty)
}

@Test func sharesAreIsolatedByAccountAndGoWithErase() {
    let suite = "share-inbox-\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let a = SharedStore.Context(accountID: "a", suite: suite)
    let b = SharedStore.Context(accountID: "b", suite: suite)
    a.queueShare(PendingShare(target: BotReference(accountId: "a", computerId: "mini", botId: "bot"), text: "x"))
    #expect(b.pendingShares.isEmpty)
    #expect(b.lastShareTarget == nil)
    a.erase()
    #expect(a.pendingShares.isEmpty)
    #expect(a.lastShareTarget == nil)
}

@Test func aShareExpiresAfterAWeek() {
    let now = Date(timeIntervalSince1970: 2_000_000_000)
    let ref = BotReference(accountId: nil, computerId: "mini", botId: "bot")
    #expect(!PendingShare(target: ref, text: "x", createdAt: now.addingTimeInterval(-6 * 24 * 3600)).isExpired(at: now))
    #expect(PendingShare(target: ref, text: "x", createdAt: now.addingTimeInterval(-8 * 24 * 3600)).isExpired(at: now))
}

@Test func aShareQueuedBeforeFilesExistedStillDecodes() throws {
    let old = #"{"id":"1","target":{"computerId":"mini","botId":"bot"},"text":"https://example.com","createdAt":0}"#
    let share = try JSONDecoder().decode(PendingShare.self, from: Data(old.utf8))
    #expect(share.files.isEmpty)
    #expect(share.text == "https://example.com")

    let file = ShareAttachment(name: "a.jpg", path: "1/0-a.jpg", kind: .image, size: 12)
    let withFile = PendingShare(id: "2", target: share.target, text: "", files: [file])
    let again = try JSONDecoder().decode(PendingShare.self, from: JSONEncoder().encode(withFile))
    #expect(again.files == [file])
}

@Test func clearingASharePutsItsFilesAway() throws {
    let suite = "share-inbox-\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let root = FileManager.default.temporaryDirectory.appending(path: "shares-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: root) }
    let files = ShareFiles(root: root)
    let context = SharedStore.Context(accountID: "a", suite: suite)
    let ref = BotReference(accountId: "a", computerId: "mini", botId: "bot")

    for id in ["1", "2"] {
        let dir = try #require(files.directory(shareId: id))
        try Data("x".utf8).write(to: dir.appending(path: "0-a.jpg"))
        context.queueShare(PendingShare(id: id, target: ref, text: "",
                                        files: [ShareAttachment(name: "a.jpg", path: "\(id)/0-a.jpg", kind: .image, size: 1)]))
    }
    let first = try #require(context.pendingShares.first?.files.first)
    #expect(files.url(for: first) != nil)

    context.clearShares(ids: ["1"], files: files)
    #expect(files.url(for: first) == nil)
    #expect(context.pendingShares.map(\.id) == ["2"])
    // The other share keeps its files.
    #expect(context.pendingShares.first?.files.first.flatMap { files.url(for: $0) } != nil)
}

@Test func aFilePathCannotLeaveTheSharesFolder() {
    let files = ShareFiles(root: FileManager.default.temporaryDirectory)
    #expect(files.url(for: ShareAttachment(name: "x", path: "../etc/passwd", kind: .image, size: 1)) == nil)
    #expect(files.url(for: ShareAttachment(name: "x", path: "/etc/passwd", kind: .image, size: 1)) == nil)
}

@Test func foldersNobodyQueuedGoOnceTheyAreOlderThanAnyShare() {
    let root = FileManager.default.temporaryDirectory.appending(path: "shares-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: root) }
    let files = ShareFiles(root: root)
    _ = files.directory(shareId: "orphan")
    files.removeStale(now: .now)
    #expect(FileManager.default.fileExists(atPath: root.appending(path: "orphan").path()))
    files.removeStale(now: .now.addingTimeInterval(PendingShare.lifetime + 2 * 24 * 3600))
    #expect(!FileManager.default.fileExists(atPath: root.appending(path: "orphan").path()))
}

@Test func aSuggestionNamesTheChatByComputerAndBot() {
    #expect(BotReference(conversationIdentifier: "mini/ada", accountId: "a")
        == BotReference(accountId: "a", computerId: "mini", botId: "ada"))
    #expect(BotReference(conversationIdentifier: "mini", accountId: "a") == nil)
    #expect(BotReference(conversationIdentifier: "/ada", accountId: "a") == nil)
    #expect(BotReference(conversationIdentifier: "mini/", accountId: "a") == nil)
    #expect(BotReference(conversationIdentifier: nil, accountId: "a") == nil)
}

@Test func theCountLineNamesPhotosAndVideos() {
    func media(_ kind: ShareAttachment.Kind) -> ShareMedia { ShareMedia(kind: kind, name: "x", size: 1, file: nil) }
    #expect(ShareSummary.countLine([media(.image)]) == "1 photo")
    #expect(ShareSummary.countLine([media(.image), media(.image), media(.image)]) == "3 photos")
    #expect(ShareSummary.countLine([media(.video)]) == "1 video")
    #expect(ShareSummary.countLine([media(.image), media(.video), media(.image)]) == "2 photos and 1 video")
    #expect(ShareSummary.duration(42) == "0:42")
    #expect(ShareSummary.duration(65) == "1:05")
    #expect(ShareSummary.duration(3_725) == "1:02:05")
}

@Test func aLinkShowsItsDomainWithoutWww() throws {
    let url = try #require(URL(string: "https://www.example.com/a/b?c=1"))
    #expect(ShareSummary.domain(url) == "example.com")
    #expect(ShareSummary.domain(url, withPath: true) == "example.com/a/b")
    #expect(ShareSummary.domain(try #require(URL(string: "https://example.com/")), withPath: true) == "example.com")
}

@MainActor
@Test func aShareWithAFileTooLargeCannotBeSent() {
    let ok = ShareMedia(kind: .image, name: "a.jpg", size: 1, file: ShareAttachment(name: "a.jpg", path: "s/0-a.jpg", kind: .image, size: 1))
    let big = ShareMedia(kind: .video, name: "v.mov", size: ShareLimits.maxFileBytes + 1, file: nil)
    #expect(ShareContent(media: [ok]).canSend)
    #expect(!ShareContent(media: [ok, big]).canSend)
    #expect(!ShareContent(media: []).canSend)
    #expect(ShareContent(text: "hi", media: []).canSend)
    #expect(ShareLimits.tooLarge == "Too large to send · up to 100 MB")
}

@Test func stagingCopiesFilesAndRefusesWhatIsOverTheLimit() throws {
    let scratch = FileManager.default.temporaryDirectory.appending(path: "staging-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: scratch) }
    let files = ShareFiles(root: scratch.appending(path: "Shares"))

    let jpeg = scratch.appending(path: "IMG_1.jpg")
    try Data(repeating: 7, count: 2048).write(to: jpeg)
    let photo = try #require(ShareStaging.stage(source: jpeg, suggestedName: "IMG_1", kind: .image, index: 0, shareId: "s", files: files))
    #expect(photo.name == "IMG_1.jpg")
    #expect(photo.size == 2048)
    #expect(photo.file.flatMap { files.url(for: $0) } != nil)

    // A video over the limit is neither copied nor sendable; the share's folder still holds just the first file.
    let movie = scratch.appending(path: "clip.mov")
    FileManager.default.createFile(atPath: movie.path(), contents: nil)
    let handle = try FileHandle(forWritingTo: movie)
    try handle.truncate(atOffset: UInt64(ShareLimits.maxFileBytes) + 1)
    try handle.close()
    let big = try #require(ShareStaging.stage(source: movie, suggestedName: nil, kind: .video, index: 1, shareId: "s", files: files))
    #expect(big.isTooLarge)
    #expect(try FileManager.default.contentsOfDirectory(atPath: scratch.appending(path: "Shares/s").path()).count == 1)

    let small = scratch.appending(path: "small.mov")
    try Data(repeating: 1, count: 100).write(to: small)
    let video = try #require(ShareStaging.stage(source: small, suggestedName: "small.mov", kind: .video, index: 2, shareId: "s", files: files))
    #expect(video.file?.kind == .video)
    #expect(video.file?.path == "s/2-small.mov")
}
