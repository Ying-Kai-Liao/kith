import KithKit
import SwiftUI

/// A person's proposal to let someone into a group, as the owner sees it in the room and in the ask sheet (the Feed draws it as
/// a "Your turn" post, `FeedQuestionPost`): who asked and where, the title, what the new person gets, and Let <name> in / Not now.
/// Answered or closed, the buttons give way to one line. The invite link is never here: the answer opens the share sheet.
struct RoomInviteCardView: View {
    let entry: Entry
    /// The group's name, for the header ("Jasmine · 5 Dec demo").
    var room: String?
    let answering: String?
    let respond: (String) -> Void

    var body: some View {
        let d = entry.data
        let options = (d.options ?? []).enumerated().map { index, option in
            DecisionOption(id: option.optionId, title: RoomInviteLogic.buttonTitle(option, name: d.roomInvite?.name), role: index == 0 ? .primary : .normal)
        }
        VStack(alignment: .leading, spacing: 6) {
            Text([d.personName.map { PersonName.shown($0) }, room].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " \u{00B7} "))
                .kithText(.label).foregroundStyle(Palette.muted)
            Text(RoomInviteLogic.title(entry)).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                .fixedSize(horizontal: false, vertical: true)
            let detail = RoomInviteLogic.detail(entry)
            if !detail.isEmpty {
                Text(detail).kithText(.secondary).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
            }
            if let result = RoomInviteLogic.resultLine(entry) {
                Text(result).kithText(.secondary).fontWeight(.medium).foregroundStyle(Palette.muted)
            } else {
                QuestionAnswerButtons(options: options, answering: answering, quiet: Palette.bubbleUser, onChoose: respond)
                    .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
        .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}
