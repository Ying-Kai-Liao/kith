#if DEBUG
import KithKit
import SwiftUI

/// The `-kithDemoScreens limit-cards` shot: a person at their monthly limit as that person reads the card, waiting and
/// answered, then the owner's card with its buttons. The card needs no store for its look.
public struct LimitCardGallery: View {
    public init() {}

    private func entry(status: String = "pending", canAnswer: Bool) -> Entry {
        let selected = status == "answered" ? #""selected":"add","# : ""
        let json = #"{"id":"l\#(status)\#(canAnswer)","botId":"b","kind":"permission","seq":1,"rev":1,"turn":1,"createdAt":1,"updatedAt":1,"data":{"status":"\#(status)",\#(selected)"toolKind":"limit","approver":"owner","canAnswer":\#(canAnswer),"ownerName":"Kai","personName":"Mia","title":"Mia reached their $20 for December across all their agents. Their last message wasn't run.","options":[{"optionId":"add","name":"Add $10","kind":"limit"},{"optionId":"raise","name":"Raise to $40","kind":"limit"},{"optionId":"leave","name":"Leave it","kind":"limit"}],"limit":{"kind":"personAll","agent":"video","person":"mia","spent":20.1,"limit":20,"month":"December","addTo":30,"raiseTo":40,"resets":"2027-01-01"}}}"# // pronoun-ok: the host's own title, as sent
        return try! JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    }

    public var body: some View {
        VStack(spacing: 16) {
            ForEach([entry(canAnswer: false), entry(status: "answered", canAnswer: false), entry(canAnswer: true)]) {
                LimitCardView(entry: $0, tint: .neutral, answering: nil) { _ in }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Palette.background)
    }
}
#endif
