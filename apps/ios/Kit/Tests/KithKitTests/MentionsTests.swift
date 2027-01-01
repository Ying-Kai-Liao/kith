import Testing
@testable import KithKit

private let names = [Mentions.Name("Ines"), Mentions.Name("Ines Duarte", you: true), Mentions.Name("林書瑜"), Mentions.Name("A guest")]

@Test func atNamesAreCutOutLongestFirstAndAnAddressIsLeftAlone() {
    #expect(Mentions.parts("@Ines Duarte and @林書瑜 hi a@Ines.example @Inesa", names: names) == [
        .init("@Ines Duarte", .you), .init(" and "), .init("@林書瑜", .other), .init(" hi a@Ines.example @Inesa"),
    ])
}

@Test func onlyListedNamesAreMarked() {
    #expect(Mentions.parts("@Rowan @A guest @ @Ines-2 see@", names: names) == [.init("@Rowan @A guest @ @Ines-2 see@")])
    #expect(Mentions.parts("請@Ines看看", names: names) == [.init("請"), .init("@Ines", .other), .init("看看")])
    #expect(Mentions.parts("", names: names) == [])
}
