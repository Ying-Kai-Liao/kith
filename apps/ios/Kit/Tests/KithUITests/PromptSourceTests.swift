import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func entry(_ kind: String = "user", prompter: EntryPrompter? = nil, label: String? = nil, nonce: String? = nil) -> Entry {
    var data = EntryData(text: "hello")
    data.prompter = prompter
    data.clientNonce = nonce
    if let label { data.thread = ThreadSummary(count: 1, lastAt: 0, authors: [], originLabel: label) }
    return Entry(id: "e1", seq: 1, botId: "helper", rev: 1, kind: kind, turn: 1, data: data, createdAt: 1000, updatedAt: 1000)
}

@Test func promptSourceSortsEveryKind() {
    for kind in ["app", "terminal"] { #expect(entry(prompter: EntryPrompter(kind: kind)).promptSource() == .own) }
    for kind in ["manager", "schedule", "agent", "person"] { #expect(entry(prompter: EntryPrompter(kind: kind, name: "x")).promptSource() == .others) }
    #expect(entry(prompter: EntryPrompter(kind: "wat")).promptSource() == .unknown)
    // An invitee's view and an optimistic local send carry no prompter: the owner's own, as today.
    #expect(entry().promptSource() == .unknown)
    #expect(entry(nonce: "n1").promptSource() == .unknown)
}

@Test func oldEntryInAScheduledThreadIsTheSchedules() {
    let old = entry(label: "scheduled: watch-quick")
    #expect(old.promptSource() == .others)
    #expect(old.resolvedPrompter() == EntryPrompter(kind: "schedule", name: "watch-quick"))
    // The thread can come from the caller (a reply, whose own data holds none).
    let reply = entry()
    let thread = ThreadSummary(count: 2, lastAt: 0, authors: [], originLabel: "scheduled: nightly")
    #expect(reply.resolvedPrompter(thread: thread)?.name == "nightly")
    #expect(reply.promptSource(thread: thread) == .others)
}

@Test func otherThreadLabelsAndStampedPromptersAreLeftAlone() {
    #expect(entry(label: "asked from a terminal").promptSource() == .unknown)
    #expect(entry(label: "scheduled:  ").promptSource() == .unknown)
    // A stamped prompter wins over the thread's label.
    #expect(entry(prompter: EntryPrompter(kind: "app"), label: "scheduled: x").promptSource() == .own)
}

@Test func onlyUserEntriesHaveASource() {
    #expect(entry("agent", prompter: EntryPrompter(kind: "schedule", name: "x")).promptSource() == .unknown)
}

@Test func topicLatestCreditsWhoStartedIt() {
    let names = PromptNames()
    #expect(TopicLatest.name(entry(prompter: EntryPrompter(kind: "app")), prompters: names) == "You")
    #expect(TopicLatest.name(entry(), prompters: names) == "You")
    #expect(TopicLatest.name(entry(prompter: EntryPrompter(kind: "schedule", name: "daily")), prompters: names) == "daily")
    #expect(TopicLatest.name(entry(prompter: EntryPrompter(kind: "manager")), prompters: names) == "a flow manager")
    #expect(TopicLatest.name(entry("agent"), prompters: names) == nil)
}

@Test func groupingSeparatesOthersFromTheOwner() {
    let sched = entry(prompter: EntryPrompter(kind: "schedule", name: "daily"))
    #expect(ThreadFeed.authorKey(sched) == "prompt:daily")
    #expect(ThreadFeed.authorKey(entry(prompter: EntryPrompter(kind: "app"))) == "user")
    #expect(ThreadFeed.authorKey(entry()) == "user")
}
