import KithKit
import SwiftUI

/// The red mark beside a message the host holds, as a person chat's failed bubble has it.
struct HeldSendMark: View {
    var body: some View {
        Image(systemName: "exclamationmark.circle.fill")
            .font(.system(size: 20))
            .foregroundStyle(Palette.danger)
            .accessibilityHidden(true)
    }
}

/// Under a message the host holds: the host's words and, for whoever may, Retry. Nothing for any other entry.
struct HeldSendLine: View {
    let entry: Entry
    /// The mark leads the line, for a row with no bubble to stand beside.
    var marked = false
    var alignment: TextAlignment = .trailing
    @Environment(BotStore.self) private var model

    var body: some View {
        if let send = entry.data.send {
            HStack(spacing: 6) {
                if marked { HeldSendMark() }
                if model.isRetryingSend(entry) {
                    Text("Sending…").foregroundStyle(Palette.muted)
                } else if model.mayRetrySend(entry) {
                    Button { model.retrySend(entry) } label: {
                        Text("\(send.text) · Retry")
                            .foregroundStyle(Palette.danger)
                            .multilineTextAlignment(alignment)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("\(send.text). Retry sending"))
                } else {
                    Text(send.text).foregroundStyle(Palette.danger).multilineTextAlignment(alignment)
                }
            }
            .kithText(.secondary)
        }
    }
}
