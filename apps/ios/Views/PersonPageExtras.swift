import KithKit
import KithUI
import SwiftUI

#if DEBUG
/// The `-kithDemoScreens person` and `person-paused` shots: Sam's page over a fixed People list, no host.
struct DemoPersonPage: View {
    let store: BotStore
    @State private var people: PeopleStore

    let personId: String
    var contactId: String?

    init(store: BotStore, paused: Bool, personId: String = "sam", contactId: String? = nil) {
        self.store = store
        self.personId = personId
        self.contactId = contactId
        _people = State(initialValue: PeopleStore.demo(paused: paused))
    }

    var body: some View { PersonPageView(personId: personId, people: people, store: store, memoryDemo: [
        "ada": ["preferences.md", "trip-plans.md", "recipes.md"], "remy": []], contactId: contactId) }
}
#endif
