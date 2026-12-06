import KithKit
import SwiftUI

/// Add people: one sheet, two tabs (people-share board). Scan reads someone's code with the camera and adds at once;
/// My code shows the account's own to be scanned or sent as a link. A link opened from outside lands on the same sheet
/// with the confirm card over it.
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
            if showsCard { AddPeopleResultCard(model: model).transition(.move(edge: .bottom).combined(with: .opacity)) }
        }
        .animation(.snappy(duration: 0.28), value: model.phase)
        .task { await model.loadMine() }
        .onChange(of: model.phase) { _, phase in
            // A link asked first and is added: the chat is where it lands. A scan stays on its card (Added, Message).
            if case .added = phase, model.addedVia == .link {
                model.openAddedChat()
                dismiss()
            }
        }
    }

    /// The card over the sheet: working, the confirm of a link, the added scan, or one neutral line.
    private var showsCard: Bool {
        switch model.phase {
        case .idle: false
        case .line: model.tab == .code
        default: true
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

/// Face, name and what comes next, over a dimmed sheet.
private struct AddPeopleResultCard: View {
    @Bindable var model: AddPeopleModel

    var body: some View {
        ZStack(alignment: .bottom) {
            Color.black.opacity(0.28).ignoresSafeArea()
                .onTapGesture { if case .line = model.phase { model.dismissResult() } }
            card.padding(10)
        }
    }

    @ViewBuilder private var card: some View {
        VStack(spacing: 8) {
            switch model.phase {
            case .confirm(let person):
                face(person)
                Button("Add \(person.display)") { Task { await model.confirm() } }
                    .buttonStyle(.ink).frame(maxWidth: .infinity)
                Button("Cancel") { model.dismissResult() }.buttonStyle(.plain).foregroundStyle(Palette.muted).frame(height: 36)
            case .added(let person, _):
                face(person)
                Label("Added", systemImage: "checkmark").font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.muted)
                Button("Message \(person.display)") { model.openAddedChat(); model.dismissResult() }
                    .buttonStyle(.ink).frame(maxWidth: .infinity)
                Button("Done") { model.dismissResult() }.buttonStyle(.plain).foregroundStyle(Palette.muted).frame(height: 36)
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

    @ViewBuilder private func face(_ person: AddPeopleModel.Person) -> some View {
        SkyPatch(id: person.userId, size: 64)
        Text(person.display).font(.system(size: 20, weight: .bold)).foregroundStyle(Palette.ink).padding(.bottom, 8)
    }
}
