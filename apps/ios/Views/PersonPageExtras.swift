import KithKit
import KithUI
import SwiftUI

#if DEBUG
/// The `-kithDemoScreens person`, `person-paused` and `person-pushed` shots: Sam's page over a fixed People list, no host.
/// `pushed` draws it as People pushes it (Back "People") instead of the sheet root a chat opens.
struct DemoPersonPage: View {
    let store: BotStore
    @State private var people: PeopleStore

    let personId: String
    var contactId: String?
    var pushed = false

    init(store: BotStore, paused: Bool, personId: String = "sam", contactId: String? = nil, pushed: Bool = false, people: PeopleStore? = nil) {
        self.store = store
        self.personId = personId
        self.contactId = contactId
        self.pushed = pushed
        _people = State(initialValue: people ?? PeopleStore.demo(paused: paused))
    }

    /// Sam spent $6 of a $20 limit on Ada; Remy has none.
    private var spend: [String: PeopleSpend] {
        func answer(_ agent: String, _ budget: String) -> PeopleSpend? {
            let json = Data(#"{"agent":"\#(agent)","month":"2026-12","people":{"\#(personId)":6},"budgets":{"\#(personId)":\#(budget)}}"#.utf8)
            return (try? JSONDecoder().decode(AgentPeople.self, from: json)).map { PeopleSpend(store: store, agent: agent, demo: $0) }
        }
        return ["ada": answer("ada", "20"), "remy": answer("remy", "null")].compactMapValues { $0 }
    }

    var body: some View {
        if pushed {
            NavigationStack {
                Color.clear.navigationDestination(isPresented: .constant(true)) { page(back: "People").hidesSystemNavigationBar() }
            }
        } else {
            page(back: nil)
        }
    }

    private func page(back: String?) -> some View {
        PersonPageView(personId: personId, people: people, store: store, memoryDemo: [
            "ada": ["preferences.md", "trip-plans.md", "recipes.md"], "remy": []], contactId: contactId, back: back, spendDemo: spend)
    }
}
#endif
