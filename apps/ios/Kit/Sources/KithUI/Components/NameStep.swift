import KithKit
import SwiftUI

/// "What's your name?" (designer group-people, screen 6): the name is required, the photo is not. Before joining by an
/// invite, and once more for someone who joined without a name, where `skip` lets them past.
public struct NameStepView: View {
    private let subtitle: String
    private let button: String
    private let footer: String
    private let photo: URL?
    private let changePhoto: () -> Void
    private let save: (String) async -> Bool
    private let skip: (() -> Void)?
    @State private var name: String
    @State private var saving = false
    @State private var failed = false

    /// `photo`: the one the person has of their own, nil for none. `save` answers false when the name did not stick.
    public init(subtitle: String, button: String, footer: String, photo: URL? = nil, name: String = "",
                changePhoto: @escaping () -> Void, save: @escaping (String) async -> Bool, skip: (() -> Void)? = nil) {
        self.subtitle = subtitle
        self.button = button
        self.footer = footer
        self.photo = photo
        self.changePhoto = changePhoto
        self.save = save
        self.skip = skip
        _name = State(initialValue: name)
    }

    /// Nil while what is typed would not be shown as a name (blank, or an address).
    private var typed: String? { PersonName.usable(name) }

    public var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Text(NameStepWords.title).font(.title2.weight(.bold)).foregroundStyle(Palette.text)
                Text(subtitle).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.center)
                    .frame(maxWidth: 290).padding(.top, 8)
                Button(action: changePhoto) {
                    VStack(spacing: 14) {
                        face.overlay(alignment: .bottomTrailing) {
                            Image(systemName: "camera").font(.system(size: 14, weight: .medium)).foregroundStyle(Palette.background)
                                .frame(width: 34, height: 34).background(Palette.ink, in: Circle())
                                .overlay(Circle().strokeBorder(Palette.background, lineWidth: 2))
                                .offset(x: 4, y: 4)
                        }
                        if photo == nil {
                            (Text("Add a photo").fontWeight(.semibold).foregroundStyle(Palette.text)
                                + Text(" (optional)").foregroundStyle(Palette.secondary)).font(.subheadline)
                        } else {
                            Text("Change photo").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                        }
                    }
                }
                .buttonStyle(.plain)
                .disabled(saving)
                .padding(.top, 22)
                TextField(NameStepWords.field, text: $name)
                    .textContentType(.name)
                    .textInputAutocapitalization(.words)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .onSubmit(send)
                    .disabled(saving)
                    .padding(.horizontal, 16).frame(minHeight: 52)
                    .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
                    .padding(.top, 24)
                if failed {
                    Text(NameStepWords.failed).font(.footnote).foregroundStyle(Palette.danger).multilineTextAlignment(.center).padding(.top, 10)
                }
                Button(action: send) {
                    ZStack {
                        Text(button).opacity(saving ? 0 : 1)
                        if saving { Spinner(size: 18) }
                    }
                    .frame(maxWidth: .infinity, minHeight: 28)
                }
                .buttonStyle(.primary)
                .disabled(saving || typed == nil)
                .padding(.top, 16)
                if let skip {
                    Button("Skip", action: skip).buttonStyle(.plain).font(.subheadline.weight(.semibold))
                        .foregroundStyle(Palette.secondary).frame(minHeight: 44).disabled(saving).padding(.top, 4)
                }
                Text(footer).font(.footnote).foregroundStyle(Palette.secondary).multilineTextAlignment(.center).padding(.top, 14)
            }
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.background)
    }

    @ViewBuilder private var face: some View {
        if let photo {
            AsyncImage(url: photo) { $0.resizable().scaledToFill() } placeholder: { Circle().fill(Palette.panel) }
                .frame(width: 104, height: 104).clipShape(Circle())
        } else if let typed {
            PersonFace(name: typed, id: typed, size: 104)
        } else {
            Circle().fill(Palette.panel).frame(width: 104, height: 104)
                .overlay(Circle().strokeBorder(Palette.border, lineWidth: 1))
                .overlay(Image(systemName: "person").font(.system(size: 40)).foregroundStyle(Palette.secondary))
        }
    }

    /// One save at a time: a double tap saves once, so the join runs once.
    private func send() {
        guard !saving, let typed else { return }
        saving = true
        failed = false
        Task {
            failed = !(await save(typed))
            saving = false
        }
    }
}
