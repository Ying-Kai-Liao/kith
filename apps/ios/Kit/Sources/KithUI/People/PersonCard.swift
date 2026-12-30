import KithKit
import SwiftUI

/// A person's face in a group, which opens their card. The tap area is at least 44 pt, whatever the face's size.
struct PersonFaceButton: View {
    let face: RoomFace
    let room: String
    var size: CGFloat = 36
    @State private var card = false
    @Environment(BotStore.self) private var model

    var body: some View {
        let reach = min(0, (size - 44) / 2)
        Button { card = true } label: {
            PersonFace(name: face.name, id: face.seed, size: size, picture: model.picture(face, in: room), sky: face.sky)
                .contentShape(Circle().inset(by: reach))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(face.name.isEmpty ? "You" : face.name)
        .accessibilityHint("Shows their profile")
        .kithSheet(isPresented: $card) { PersonCardSheet(face: face, room: room).environment(model) }
    }
}

/// The profile card: photo, name and role in this group. Nothing else.
struct PersonCardSheet: View {
    let face: RoomFace
    let room: String
    @Environment(BotStore.self) private var model

    var body: some View {
        // The photo or role may change while the card is open.
        let now = model.face(face.id, name: face.name, in: room, sky: face.sky)
        ScrollView {
            VStack(spacing: 6) {
                PersonFace(name: now.name, id: now.seed, size: 132, picture: model.picture(now, in: room), sky: now.sky)
                    .padding(.bottom, 8)
                Text(now.name.isEmpty ? "You" : MemberRoomLogic.capitalized(now.name))
                    .font(KithFonts.inter(22, semibold: true, relativeTo: .title2))
                    .foregroundStyle(Palette.ink)
                if let role = now.role {
                    Text(role).kithText(.body).foregroundStyle(Palette.muted)
                }
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 24)
            .padding(.top, 36)
            .padding(.bottom, 24)
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationDetents([.height(300), .medium])
        .presentationCornerRadius(KithRadius.sheet)
    }
}

/// A person on the members page of an invited person's room: face, name and how they came to be here.
struct PersonMemberRow: View {
    let face: RoomFace
    let room: String
    var you = false

    var body: some View {
        let name = MemberRoomLogic.capitalized(face.name)
        HStack(spacing: 14) {
            PersonFaceButton(face: face, room: room, size: 46)
            VStack(alignment: .leading, spacing: 2) {
                Text(you ? "\(name) (you)" : name).font(KithFonts.inter(16, semibold: true)).foregroundStyle(Palette.ink)
                if let role = face.role { Text(role).kithText(.secondary).foregroundStyle(Palette.muted) }
            }
            Spacer(minLength: 8)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
    }
}

/// The owner's own row on the owner's members page.
struct OwnerPageRow: View {
    let room: String
    @Environment(BotStore.self) private var model
    @Environment(\.accountName) private var accountName

    var body: some View {
        PageRow(title: accountName.map { "\($0) (you)" } ?? "You", subtitle: RoomFaces.ownerRole) {
            PersonFaceButton(face: model.ownFace(in: room, name: accountName ?? ""), room: room, size: 46)
        }
    }
}
