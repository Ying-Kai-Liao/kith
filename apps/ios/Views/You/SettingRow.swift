import KithKit
import KithUI
import SwiftUI

/// A page-kit settings row: a 46 pt tile, a title and optional subtitle, and any trailing view (a toggle, a menu
/// value, a chevron). The same 46 pt rhythm as `PageRow`, whose trailing slot only takes fixed things.
struct SettingRow<Trailing: View>: View {
    let title: String
    var subtitle: String?
    let picture: AnyView
    @ViewBuilder let trailing: Trailing

    init(_ title: String, subtitle: String? = nil, icon: String, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.subtitle = subtitle
        self.picture = AnyView(SettingTile(systemName: icon))
        self.trailing = trailing()
    }

    init<Picture: View>(_ title: String, subtitle: String? = nil, @ViewBuilder picture: () -> Picture, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.subtitle = subtitle
        self.picture = AnyView(picture())
        self.trailing = trailing()
    }

    var body: some View {
        HStack(spacing: 14) {
            picture.frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                if let subtitle {
                    Text(subtitle).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 8)
            trailing.fixedSize()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// The panel tile behind a settings row's symbol (the page kit's `TileIcon`, which stays inside KithUI).
struct SettingTile: View {
    let systemName: String

    var body: some View {
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: systemName).font(.system(size: 18, weight: .medium)).foregroundStyle(Palette.text))
    }
}

/// A row that picks its value from a menu: the value and small up-down chevrons on the right.
struct SettingMenuRow<ID: Hashable>: View {
    let title: String
    let icon: String
    @Binding var selection: ID
    let options: [(ID, String)]

    init(_ title: String, icon: String, selection: Binding<ID>, options: [(ID, String)]) {
        self.title = title
        self.icon = icon
        _selection = selection
        self.options = options
    }

    var body: some View {
        DropdownMenu {
            options.map { option in
                MenuItem(option.1, selected: option.0 == selection) { selection = option.0 }
            }
        } label: {
            SettingRow(title, icon: icon) {
                HStack(spacing: 6) {
                    Text(options.first { $0.0 == selection }?.1 ?? "").font(.subheadline).foregroundStyle(Palette.secondary)
                    Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary)
                }
            }
        }
    }
}

/// A row with an on/off switch.
struct SettingToggleRow: View {
    let title: String
    let icon: String
    let isOn: Binding<Bool>

    init(_ title: String, icon: String, isOn: Binding<Bool>) {
        self.title = title
        self.icon = icon
        self.isOn = isOn
    }

    var body: some View {
        SettingRow(title, icon: icon) {
            Toggle(isOn: isOn) { EmptyView() }
                .toggleStyle(.kithGreen)
                .labelsHidden()
                .accessibilityLabel(title)
        }
    }
}
