import KithKit
import SwiftUI

/// Add people: one sheet, two tabs (people-share board). Scan reads someone's code with the camera and adds at once,
/// landing in the new chat; My code shows the account's own to be scanned or sent as a link.
public struct AddPeopleSheet: View {
    @Bindable var model: AddPeopleModel
    @Environment(\.dismissModal) private var dismiss

    public init(model: AddPeopleModel) { self.model = model }

    public var body: some View {
        ZStack {
            Palette.background.ignoresSafeArea()
            VStack(spacing: 0) {
                header
                switch model.tab {
                case .scan: AddPeopleScan(model: model)
                case .code: AddPeopleCode(model: model)
                }
            }
            if case .working = model.phase { ProgressView().controlSize(.large) }
            // Over the sheet, not under it: the person showing their code is the one who hears "<name> added you".
            PeopleAddedBanner(chats: model.chats) { contactId in
                model.openChat(contactId)
                dismiss()
            }
        }
        .task { await model.loadMine() }
        .onChange(of: model.phase) { _, phase in
            // Added: the chat is where it lands (an empty one with "You added <name>").
            if case .added = phase {
                model.openAddedChat()
                dismiss()
            }
        }
    }

    private var header: some View {
        HStack {
            Color.clear.frame(width: 34, height: 34)
            Spacer()
            HStack(spacing: 0) {
                tabButton("Scan", .scan)
                tabButton("My code", .code)
            }
            .padding(3)
            .background(Palette.panel, in: Capsule())
            Spacer()
            Button { dismiss() } label: {
                Image(systemName: "xmark").font(.system(size: 14, weight: .bold)).foregroundStyle(Palette.ink)
                    .frame(width: 34, height: 34).background(Palette.panel, in: Circle())
            }
            .accessibilityLabel(Text("Close"))
        }
        .padding(.horizontal, 12).padding(.top, 14).padding(.bottom, 6)
    }

    private func tabButton(_ title: String, _ tab: AddPeopleModel.Tab) -> some View {
        let on = model.tab == tab
        return Button {
            model.tab = tab
            model.dismissResult()
        } label: {
            Text(title).font(.system(size: 13.5, weight: on ? .semibold : .medium)).foregroundStyle(Palette.ink)
                .padding(.horizontal, 16).frame(height: 30)
                .background(on ? Palette.background : .clear, in: Capsule())
                .shadow(color: .black.opacity(on ? 0.12 : 0), radius: 3, y: 1)
        }
        .buttonStyle(.plain)
    }
}

/// An opened /p/ link or `kith://contact` link: the confirm card on its own over whatever screen was up, dimmed (never
/// inside the Add people sheet, over the person's own code). Add adds and opens the chat; Cancel closes it.
public struct AddPeopleLinkCard: View {
    @Bindable var model: AddPeopleModel
    let close: () -> Void

    public init(model: AddPeopleModel, close: @escaping () -> Void) {
        self.model = model
        self.close = close
    }

    public var body: some View {
        ZStack(alignment: .bottom) {
            Color.black.opacity(0.32).ignoresSafeArea()
                .onTapGesture { if case .line = model.phase { model.dismissResult() } }
            card.padding(10)
        }
        .onChange(of: model.phase) { _, phase in
            switch phase {
            case .added:
                model.openAddedChat()
                close()
            case .idle:
                close()
            default: break
            }
        }
    }

    @ViewBuilder private var card: some View {
        VStack(spacing: 8) {
            switch model.phase {
            case .confirm(let person):
                PersonFace(name: person.display, id: person.userId, size: 64)
                Text(person.display).font(.system(size: 20, weight: .bold)).foregroundStyle(Palette.ink).padding(.bottom, 8)
                Button { Task { await model.confirm() } } label: {
                    Text("Add \(PersonName.mention(person.display))").font(.headline).frame(maxWidth: .infinity, minHeight: 50)
                }
                .buttonStyle(.ink)
                Button("Cancel") { model.dismissResult() }.buttonStyle(.plain).foregroundStyle(Palette.muted).frame(height: 36)
            case .line(let text):
                Text(text).kithText(.body).foregroundStyle(Palette.ink).multilineTextAlignment(.center).padding(.vertical, 10)
                Button("OK") { model.dismissResult() }.buttonStyle(.plain).foregroundStyle(Palette.muted).frame(height: 36)
            default:
                ProgressView().padding(.vertical, 28)
            }
        }
        .padding(.horizontal, 18).padding(.top, 22).padding(.bottom, 12)
        .frame(maxWidth: .infinity)
        .background(Palette.background, in: RoundedRectangle(cornerRadius: 30, style: .continuous))
        .shadow(color: .black.opacity(0.25), radius: 20, y: 8)
    }
}
