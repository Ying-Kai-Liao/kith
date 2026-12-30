import KithKit
import SwiftUI

/// The name the owner is shown for one person, and the field that changes it (`setPersonName`). The name a person has on
/// their own account always shows instead, so the row says when the typed one is only kept.
public struct PersonNameRow: View {
    private let name: String
    private let typed: String?
    private let disabled: Bool
    private let save: (String) -> Void
    @State private var asking = false
    @State private var draft = ""

    public init(name: String, typed: String?, disabled: Bool, save: @escaping (String) -> Void) {
        self.name = name
        self.typed = typed
        self.disabled = disabled
        self.save = save
    }

    public var body: some View {
        PageSection("Name") {
            PageGrid {
                PageRow(title: name, subtitle: "The name you see", trailing: .chevron, open: { draft = typed ?? (name == PersonName.nobody ? "" : name); asking = true }) {
                    TileIcon(systemName: "pencil")
                }
                .disabled(disabled)
            }
        }
        .alert("Name", isPresented: $asking) {
            TextField(NameStepWords.field, text: $draft).textInputAutocapitalization(.words)
            Button("Save") { if let next = PersonName.usable(draft) { save(next) } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Only you see this. A name set on this person's own account shows instead.")
        }
    }
}
