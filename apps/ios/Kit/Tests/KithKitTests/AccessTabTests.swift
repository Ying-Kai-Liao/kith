import Foundation
import Testing
@testable import KithKit

@Test func theAccessTabKeepsTheKeysThisAgentHolds() {
    let keys = [
        KeyRecord(profile: "notion/sam", service: "notion", account: "sam", agents: ["coder", "designer"]),
        KeyRecord(profile: "github/work", service: "github", account: "work", agents: ["coder"]),
        KeyRecord(profile: "slack/team", service: "slack", account: "team", agents: ["designer"]),
    ]
    let mine = AccessTab.keys(keys, for: "coder")
    #expect(mine.map(\.profile) == ["github/work", "notion/sam"])
    #expect(AccessTab.accountTitle(mine[0]) == "github · work")
    #expect(AccessTab.keys(keys, for: "nobody").isEmpty)
}

@Test func aKeyDetailSaysKeychainAndWhenItWasLastUsed() {
    let used = KeyRecord(profile: "a/b", service: "a", account: "b", lastUsed: "2026-10-25T08:12:00Z")
    let never = KeyRecord(profile: "a/c", service: "a", account: "c")
    #expect(AccessTab.keyDetail(used, ago: { _, _ in "3 h ago" }) == "Keychain · last used 3 h ago")
    #expect(AccessTab.keyDetail(never, ago: { _, _ in "x" }) == "Keychain · not used yet")
}

@Test func grantsGroupByPersonInTheHostsOrder() {
    let grants = [
        AccessGrant(key: "1", kind: "read", person: "sam", name: "Sam", target: "~/docs"),
        AccessGrant(key: "2", kind: "domain", person: "jo", target: "pypi.org"),
        AccessGrant(key: "3", kind: "service", person: "sam", name: "Sam", target: "notion/sam"),
        AccessGrant(key: "4", kind: "read", person: "jo", name: "Jo", target: "~/x"),
        AccessGrant(key: "5", kind: "read", person: "*", target: "~/shared"),
        AccessGrant(key: "6", kind: "domain", person: "*", target: "example.com"),
    ]
    let people = AccessTab.people(grants)
    #expect(people.map(\.id) == ["sam", "jo", "*"])
    #expect(people.map(\.name) == ["Sam", "Jo", "Everyone"])
    #expect(people[0].grants.map(\.key) == ["1", "3"])
    #expect(people[1].grants.map(\.key) == ["2", "4"])
    #expect(AccessTab.people([]).isEmpty)
}

@Test func anAllowedRuleReadsAsTheRuleItsReasonAndWhenItWasAdded() throws {
    let json = Data(#"""
    {"allowed":[{"id":"a1b2","rule":"Bash(ls /tmp)","kind":"rule","reason":"[Data Exfiltration]","added":"2026-10-29T10:00:00Z"},
                {"id":"p","rule":"\#(String(repeating: "p", count: 200))","kind":"prose","reason":"","added":""}],
     "error":"allowed.json is not usable"}
    """#.utf8)
    let list = try JSONDecoder().decode(AllowedList.self, from: json)
    #expect(list.error == "allowed.json is not usable")
    #expect(list.allowed.map(\.id) == ["a1b2", "p"])
    #expect(list.allowed[0].text() == "Bash(ls /tmp)")
    #expect(list.allowed[1].text().count == 90 && list.allowed[1].text().hasSuffix("…"))
    #expect(list.allowed[0].detail { _, _ in "2 h ago" } == "Blocked: [Data Exfiltration] · 2 h ago")
    #expect(list.allowed[1].detail { _, _ in "x" } == nil)
    #expect(try JSONDecoder().decode(AllowedList.self, from: Data(#"{"allowed":[]}"#.utf8)) == AllowedList())
}

@Test func aSentenceRuleShowsTheActionNotTheBoilerplate() {
    func prose(_ input: String) -> AllowedRule {
        AllowedRule(id: "p", rule: "The owner approved the agent \"x\" doing exactly this one thing with Bash: \(input). It is allowed, with that input only; it covers nothing else.", kind: "prose")
    }
    #expect(prose(#"{"command": "ls -la /tmp"}"#).text() == "Bash: ls -la /tmp")
    #expect(prose(#"{"a": 1}"#).text() == #"Bash: {"a": 1}"#)
    let long = prose("{\"command\": \"\(String(repeating: "z", count: 200))\"}").text()
    #expect(long.hasPrefix("Bash: zzz") && long.count == 90)
}

@Test func aRuleAlreadyRemovedIsNotAnError() {
    #expect(AccessTab.isNotFound(HostError.http(400, "Not found: it may already be removed")))
    #expect(!AccessTab.isNotFound(HostError.http(500, "boom")))
    #expect(!AccessTab.isNotFound(HostError.unreachable))
}

@Test func aRefusedOrMissingMethodHidesTheSection() {
    #expect(AccessTab.isUnavailable(HostError.http(403, "Not allowed")))
    #expect(AccessTab.isUnavailable(HostError.http(404, "Not found")))
    #expect(AccessTab.isUnavailable(HostError.http(400, "Unknown method")))
    #expect(!AccessTab.isUnavailable(HostError.http(500, "boom")))
    #expect(!AccessTab.isUnavailable(HostError.unreachable))
}

@Test func websitesForEveryoneLeavePeopleAndASitesOfOnePersonStays() {
    let grants = [
        AccessGrant(key: "1", kind: "domain", person: "*", target: "example.org"),
        AccessGrant(key: "2", kind: "domain", person: "sam", name: "Sam", target: "example.com"),
    ]
    #expect(AccessTab.websites(grants).map(\.key) == ["1"])
    #expect(AccessTab.people(grants).map(\.name) == ["Sam"])
    #expect(AccessTab.people([grants[0]]).isEmpty)
}

@Test func someoneTheAgentIsSharedWithIsListedEvenWithNoGrant() throws {
    let answer = try JSONDecoder().decode(AgentPeople.self, from: Data(
        #"{"agent":"coder","month":"2026-12","people":{},"budgets":{"sam":null,"jo":20}}"#.utf8))
    #expect(AccessTab.shared(answer) == ["jo", "sam"])
    #expect(AccessTab.shared(nil).isEmpty)
    let grants = [AccessGrant(key: "1", kind: "read", person: "sam", name: "Sam", target: "~/docs")]
    let people = AccessTab.people(grants, shared: AccessTab.shared(answer)) { $0 == "jo" ? "Jo" : nil }
    #expect(people.map(\.name) == ["Sam", "Jo"])
    #expect(people[1].grants.isEmpty)
    #expect(AccessTab.people([], shared: ["kim"]).map(\.name) == ["kim"])
}

@Test func websitesShowOnceSharedOrTheOwnerAddedOne() throws {
    let own = AccessGrant(key: "1", kind: "domain", person: "*", target: "example.org", approvedBy: "owner")
    let unmarked = AccessGrant(key: "2", kind: "domain", person: "*", target: "example.net")
    let packaged = AccessGrant(key: "3", kind: "domain", person: "*", target: "example.com", approvedBy: "package")
    let shared = try JSONDecoder().decode(AgentPeople.self, from: Data(
        #"{"agent":"coder","month":"2026-12","people":{},"budgets":{"sam":null}}"#.utf8))
    #expect(AccessTab.showsWebsites([own], people: nil))
    #expect(AccessTab.showsWebsites([unmarked], people: nil))
    #expect(!AccessTab.showsWebsites([packaged], people: nil))
    #expect(!AccessTab.showsWebsites([], people: nil))
    #expect(AccessTab.showsWebsites([packaged], people: shared))
    #expect(AccessTab.showsWebsites([], people: shared))
}

@Test func theLedgerKeepsWhoApprovedARow() throws {
    let json = Data(#"""
    {"grants":[{"key":"a","kind":"domain","person":"*","target":"example.org","approved_by":"package"},
               {"key":"b","kind":"domain","person":"*","target":"example.net","approved_by":null},
               {"key":"c","kind":"domain","person":"*","target":"example.com"}]}
    """#.utf8)
    let rows = try JSONDecoder().decode(AccessLedger.self, from: json).grants
    #expect(rows.map(\.isFromPackage) == [true, false, false])
    let added = try JSONDecoder().decode(AccessLedger.Added.self, from: Data(
        #"{"added":{"key":"d","kind":"domain","person":"*","target":"example.org","approved_by":"owner"}}"#.utf8))
    #expect(added.added?.approvedBy == "owner")
}

@Test func aTypedAddressOrALinkGivesItsHost() {
    #expect(Websites.host(in: "example.org") == "example.org")
    #expect(Websites.host(in: "  Docs.Example.org. ") == "docs.example.org")
    #expect(Websites.host(in: "https://docs.example.org/a/b?c=1") == "docs.example.org")
    #expect(Websites.host(in: "docs.example.org/page") == "docs.example.org")
    for bad in ["", "example", "two words.org", "*.example.org", "example..org", "ftp://example.org", "me@example.org", "example.org:80"] {
        #expect(Websites.host(in: bad) == nil, "\(bad)")
    }
}

@Test func theAddButtonNamesTheHostReadFromALink() {
    #expect(Websites.addButton("") == "Add")
    #expect(Websites.addButton("Example.org") == "Add")
    #expect(Websites.addButton("https://docs.example.org/x") == "Add docs.example.org")
    let grants = [AccessGrant(key: "1", kind: "domain", person: "*", target: "example.org"),
                  AccessGrant(key: "2", kind: "domain", person: "sam", target: "example.com")]
    #expect(Websites.isListed("Example.org", in: grants))
    #expect(!Websites.isListed("example.com", in: grants))
}
