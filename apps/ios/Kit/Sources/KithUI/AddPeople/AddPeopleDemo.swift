#if DEBUG
import KithKit
import Foundation

/// The `people-*` demos (`-kithDemoScreens people-scan`, `people-code`, `people-confirm`, `people-found`): a cloud that
/// knows Kai's own code and Ben's, so the sheet runs without an account.
public struct DemoPeopleCloud: PeopleCodesCloud {
    /// Kai's name on the My code card in the shots.
    public static let myName = "Kai"
    public static let myCodeValue = "KaiDemoCode00000000001"
    public static let benCode = "BenDemoCode00000000002"

    public init() {}

    public func myCode() async throws -> MyCode { MyCode(code: Self.myCodeValue, link: "https://kithbot.app/p/\(Self.myCodeValue)") }
    public func resetMyCode() async throws -> MyCode { try await myCode() }
    public func lookupCode(_ code: String) async throws -> CodeOwner {
        guard code == Self.benCode else { throw CloudError(status: 404, code: CloudErrorCode.notFound.rawValue) }
        return CodeOwner(userId: "ben", name: "Ben")
    }
    public func addContact(code: String, via: ContactAddVia) async throws -> Contact {
        Contact(contactId: "ben", other: ContactPerson(userId: "ben", name: "Ben"), role: .invitee, epoch: 1, base: 1, live: true)
    }
}

extension DemoScreens {
    public static var isPeople: Bool { name?.hasPrefix("people-") == true }
}
#endif

#if DEBUG
import SwiftUI

/// A still of the pencil menu (the real one is a system menu that can't be held open for a screenshot): the three rows the
/// board draws, under the top right button.
public struct DemoComposeMenu: View {
    public init() {}

    public var body: some View {
        ZStack(alignment: .topTrailing) {
            Color.black.opacity(0.08).ignoresSafeArea()
            VStack(spacing: 1) {
                row("Add people", "person.badge.plus")
                row("New agent", "plus.square")
                row("New group", "person.2")
            }
            .padding(6).frame(width: 214)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .shadow(color: .black.opacity(0.18), radius: 20, y: 10)
            .padding(.trailing, 12).padding(.top, 100)
        }
    }

    private func row(_ title: String, _ icon: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).frame(width: 22)
            Text(title).font(.system(size: 15, weight: .medium))
            Spacer()
        }
        .foregroundStyle(Palette.ink).padding(.horizontal, 12).frame(height: 44)
    }
}
#endif
