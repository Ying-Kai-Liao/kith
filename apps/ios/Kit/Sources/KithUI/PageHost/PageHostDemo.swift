#if DEBUG
import KithKit
import SwiftUI

/// The `-kithDemoScreens page-host-<a|b|c|diagram>` shots: the reader on each shared fixture (apps/shared/page-host/
/// fixtures, copied into Resources/PageHost/Fixtures), and the diagram viewer opened on a-plan-review's wide diagram.
public struct PageHostDemo: View {
    let name: String

    public init(name: String) { self.name = name }

    /// The demo asks the page to open its first diagram, once it has drawn (see PageWebView's didFinish).
    static var opensDiagram: Bool { DemoScreens.name == "page-host-diagram" }

    private var fixture: (file: String, title: String) {
        switch name {
        case "page-host-b": ("b-full-page-cdn.html", "Full page, CDN mermaid")
        case "page-host-c": ("c-notes.md", "Notes")
        default: ("a-plan-review.html", "Photo Sync: Plan Review")
        }
    }

    public var body: some View {
        PageReader(
            source: PageReaderSource(
                id: name, title: fixture.title, fileName: fixture.file, agentBot: nil, agent: "architect",
                subtitle: "architect · page · 2h", load: { [file = fixture.file] in PageHostFiles.fixture(named: file) }),
            canAsk: false
        ) { _, _ in EmptyView() }
            .background(Palette.background)
    }
}
#endif
