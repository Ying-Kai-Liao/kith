import KithKit
import SwiftUI

private struct OpenGroupRoutineKey: EnvironmentKey {
    nonisolated(unsafe) static let defaultValue: ((GroupRoutineRef) -> Void)? = nil
}

extension EnvironmentValues {
    /// Opens a group routine's page. Set where a chat can push it (`groupRoutineHost`); nil elsewhere, where the name is text.
    var openGroupRoutine: ((GroupRoutineRef) -> Void)? {
        get { self[OpenGroupRoutineKey.self] }
        set { self[OpenGroupRoutineKey.self] = newValue }
    }
}

/// "Routine Reading list" under an agent's message that a group routine's run posted (designer: routines/group-routines,
/// step 3). The owner taps it to open the routine; for an invited person it is plain text and opens nothing.
struct RoutineNameLine: View {
    let entry: Entry
    @Environment(BotStore.self) private var model
    @Environment(\.openGroupRoutine) private var open

    var body: some View {
        if entry.kind == "agent", let routine = entry.data.routine, let name = routine.shownName {
            let words = (Text("Routine").fontWeight(.semibold).foregroundStyle(Palette.ink) + Text(" " + name).foregroundStyle(Palette.muted))
                .font(.footnote)
                .lineLimit(1)
            if model.isOwner, model.myRooms[entry.botId] == nil, let open, let id = routine.id {
                Button { open(GroupRoutineRef(room: entry.botId, routineId: id)) } label: { words }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Routine \(name)")
                    .accessibilityHint("Opens the routine")
            } else {
                words.accessibilityLabel("Routine \(name)")
            }
        }
    }
}

private struct GroupRoutineHost: ViewModifier {
    @Environment(BotStore.self) private var model
    @State private var opened: GroupRoutineRef?

    func body(content: Content) -> some View {
        content
            .environment(\.openGroupRoutine) { opened = $0 }
            .navigationDestination(item: $opened) { ref in
                GroupRoutinePageHost(ref: ref, back: model.bots[ref.room]?.name ?? "Chat").environment(model)
            }
    }
}

extension View {
    /// A chat whose routine lines open the routine's page, pushed over the chat.
    func groupRoutineHost() -> some View { modifier(GroupRoutineHost()) }
}
