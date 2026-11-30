import Testing
@testable import KithUI

@Suite struct PageLayoutTests {
    @Test func gutterIsTwentyOnPhonesAndFortyFourFromSevenHundred() {
        #expect(PageLayout.gutter(forWidth: 393) == 20)
        #expect(PageLayout.gutter(forWidth: 699.5) == 20)
        #expect(PageLayout.gutter(forWidth: 700) == 44)
        #expect(PageLayout.gutter(forWidth: 1024) == 44)
    }
}
