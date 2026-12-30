import KithKit
import KithUI
import SwiftUI

/// What people asked this computer to do, newest first: everyone's, or one person's.
struct ActivitySheet: View {
    let people: PeopleStore
    var personId: String?

    var body: some View {
        CardForm {
            CardSection("Activity", footer: people.audit.isEmpty ? "Nothing yet. What people ask this computer to do shows here for 90 days." : nil) {
                ForEach(people.audit) { row in
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(name(row.personId)) · \(row.method)").foregroundStyle(Palette.text)
                            Text(row.time.formatted(date: .abbreviated, time: .shortened))
                                .font(.caption).foregroundStyle(Palette.tertiary)
                        }
                        Spacer()
                        Text(row.allowed ? "Allowed" : "Denied")
                            .font(.subheadline)
                            .foregroundStyle(row.allowed ? Palette.secondary : Palette.danger)
                    }
                }
            }
            if let error = people.error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Activity") }
        .refreshable { await people.loadAudit(personId: personId) }
        .task { await people.loadAudit(personId: personId) }
    }

    private func name(_ id: String) -> String { PersonName.shown(people.person(id)?.name, id: id) }
}

