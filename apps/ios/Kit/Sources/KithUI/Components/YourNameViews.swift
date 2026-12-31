import KithKit
import SwiftUI

/// The You page's "Your name" row (designer group-people, part 8). It is never titled with the name itself.
public struct YourNameRow: View {
    private let row: YourName
    private let open: () -> Void

    public init(_ row: YourName, open: @escaping () -> Void) {
        self.row = row
        self.open = open
    }

    public var body: some View {
        PageRow(title: YourName.title, subtitle: row.subtitle, trailing: row.name == nil ? .pill(YourName.add, action: open) : .chevron, wraps: true, open: open) {
            TileIcon(systemName: "pencil")
        }
    }
}

/// Stands where the name goes under the You picture while there is none.
public struct AddYourNamePill: View {
    private let action: () -> Void

    public init(action: @escaping () -> Void) { self.action = action }

    public var body: some View {
        Button(action: action) {
            Text(YourName.addYours)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 16)
                .padding(.vertical, 7)
                .background(Palette.bubbleAgent, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }
}

/// The sheet behind the row: a field, Save and Cancel, in the name question's own look.
public struct YourNameSheet: View {
    /// The account's name now, so a name set on another device while the sheet is open shows in an untouched field.
    private let current: String?
    private let save: (String) async -> Bool
    private let close: () -> Void
    @State private var edit: YourNameEdit
    @FocusState private var focused: Bool
    /// The content's own height, as in `NameStepView`.
    @State private var height: CGFloat?
    @Environment(\.dynamicTypeSize) private var typeSize

    /// `save` answers false when the name did not stick. `draft` and `failed` are for the screenshots.
    public init(current: String?, draft: String? = nil, failed: Bool = false, save: @escaping (String) async -> Bool, close: @escaping () -> Void) {
        self.current = current
        self.save = save
        self.close = close
        _edit = State(initialValue: YourNameEdit(current: current, draft: draft, failed: failed))
    }

    public var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Text(YourName.title).font(.title2.weight(.bold)).foregroundStyle(Palette.text)
                Text(YourName.note).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.center)
                    .frame(maxWidth: 290).padding(.top, 8)
                TextField(NameStepWords.field, text: $edit.draft, prompt: Text(NameStepWords.field).foregroundStyle(Palette.secondary))
                    .focused($focused)
                    .textContentType(.name)
                    .textInputAutocapitalization(.words)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .onSubmit(send)
                    .disabled(edit.saving)
                    .padding(.horizontal, 16).frame(minHeight: 52)
                    .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous)
                        .strokeBorder(edit.failed ? Palette.danger : focused ? Palette.ink : Palette.border, lineWidth: edit.failed || focused ? 1.5 : 1))
                    .padding(.top, 22)
                if edit.failed {
                    Text(NameStepWords.failed).font(.footnote).foregroundStyle(Palette.danger).multilineTextAlignment(.center).padding(.top, 10)
                }
                Button(action: send) {
                    ZStack {
                        Text("Save").opacity(edit.saving ? 0 : 1)
                        if edit.saving { Spinner(size: 18) }
                    }
                    .frame(maxWidth: .infinity, minHeight: 28)
                }
                .buttonStyle(NameStepButtonStyle())
                .disabled(!edit.canSave)
                .padding(.top, 16)
                Button("Cancel", action: close).buttonStyle(.plain).font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary).frame(minHeight: 44).disabled(edit.saving).padding(.top, 4)
            }
            .padding(.horizontal, 24)
            .padding(.top, 28)
            // The sheet is given no keyboard inset, so at large text the room to scroll Cancel above it is made here.
            .padding(.bottom, typeSize.isAccessibilitySize ? 340 : 8)
            .frame(maxWidth: .infinity)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0.rounded(.up) }
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.background)
        // At large text the fitted height and the keyboard don't both fit: the full sheet scrolls Save and Cancel up.
        .presentationDetents(typeSize.isAccessibilitySize ? [.large] : height.map { [.height($0)] } ?? [.large])
        .presentationDragIndicator(.visible)
        .interactiveDismissDisabled(edit.saving)
        .onAppear { focused = true }
        .onChange(of: current) { _, next in edit.read(next) }
    }

    private func send() {
        guard let name = edit.start() else { return }
        Task {
            let saved = await save(name)
            edit.finish(saved: saved)
            if saved { close() }
        }
    }
}
