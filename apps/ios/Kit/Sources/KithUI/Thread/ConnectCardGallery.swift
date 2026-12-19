#if DEBUG
import KithKit
import SwiftUI

/// The `-kithDemoScreens connect-<state>` shots: the real Connect card in each state, on its own (the card needs no
/// store for its look). `connect-signin`, `connect-grant`, `connect-connecting`, `connect-connected`,
/// `connect-failed`, `connect-notnow`.
public struct ConnectCardGallery: View {
    let name: String
    public init(name: String) { self.name = name }

    private func entry(plan: String, state: String = "pending", status: String = "pending") -> Entry {
        let json = #"{"id":"c1","botId":"b","kind":"permission","seq":1,"rev":1,"turn":1,"createdAt":1,"updatedAt":1,"data":{"status":"\#(status)","card":"connect","tool":"request_connection","connect":{"service":"composio-googlecalendar","title":"Google Calendar","kind":"composio","plan":"\#(plan)","agent":"personal","why":"To see your week and find a time that works for the dentist.","account":"kai@example.com","state":"\#(state)"}}}"#
        return try! JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    }

    public var body: some View {
        let card: (Entry, ConnectPhase) -> ConnectCardView = { entry, phase in
            ConnectCardView(entry: entry, agentName: "Sam", actions: ConnectActions(computer: "Studio", grant: {}, deny: {}, start: { .done },
                                                                                  check: { false }, fields: { _, _ in }), initial: phase)
        }
        VStack {
            switch name {
            case "connect-grant": card(entry(plan: "grant"), .waiting)
            case "connect-connecting": card(entry(plan: "signin"), .connecting)
            case "connect-connected": card(entry(plan: "signin", state: "connected", status: "answered"), .waiting)
            case "connect-failed": card(entry(plan: "signin"), .failed)
            case "connect-notnow": card(entry(plan: "signin", state: "denied", status: "answered"), .waiting)
            default: card(entry(plan: "signin"), .waiting)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .padding(.top, 80)
        .background(Palette.background)
    }
}
#endif
