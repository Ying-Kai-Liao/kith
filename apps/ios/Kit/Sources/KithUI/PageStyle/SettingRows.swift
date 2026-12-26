import KithKit
import SwiftUI

/// A page-kit settings row: a 46 pt tile, a title and optional subtitle, and any trailing view (a toggle, a menu
/// value, a chevron). The same 46 pt rhythm as `PageRow`, whose trailing slot only takes fixed things.
public struct SettingRow<Trailing: View>: View {
    let title: String
    var subtitle: String?
    let picture: AnyView
    /// The title and subtitle take the lines they need, for a line that must not be cut off.
    var wraps = false
    @ViewBuilder let trailing: Trailing

    public init(_ title: String, subtitle: String? = nil, icon: String, wraps: Bool = false, @ViewBuilder trailing: () -> Trailing) {
        self.wraps = wraps
        self.title = title
        self.subtitle = subtitle
        self.picture = AnyView(TileIcon(systemName: icon))
        self.trailing = trailing()
    }

    public init<Picture: View>(_ title: String, subtitle: String? = nil, @ViewBuilder picture: () -> Picture, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.subtitle = subtitle
        self.picture = AnyView(picture())
        self.trailing = trailing()
    }

    public var body: some View {
        HStack(spacing: 14) {
            picture.frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(wraps ? nil : 1)
                if let subtitle {
                    Text(subtitle).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(wraps ? nil : 1)
                }
            }
            .fixedSize(horizontal: false, vertical: wraps)
            Spacer(minLength: 8)
            trailing.fixedSize()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// A row that picks its value from a menu: the value and small up-down chevrons on the right.
public struct SettingMenuRow<ID: Hashable>: View {
    let title: String
    let icon: String
    @Binding var selection: ID
    let options: [(ID, String)]

    public init(_ title: String, icon: String, selection: Binding<ID>, options: [(ID, String)]) {
        self.title = title
        self.icon = icon
        _selection = selection
        self.options = options
    }

    public var body: some View {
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

/// A row with an on/off switch. The switch is ink, not green (Kai, 2026-12-08).
public struct SettingToggleRow: View {
    let title: String
    var subtitle: String?
    let icon: String
    let isOn: Binding<Bool>
    var wraps = false

    public init(_ title: String, subtitle: String? = nil, icon: String, isOn: Binding<Bool>, wraps: Bool = false) {
        self.wraps = wraps
        self.title = title
        self.subtitle = subtitle
        self.icon = icon
        self.isOn = isOn
    }

    public var body: some View {
        SettingRow(title, subtitle: subtitle, icon: icon, wraps: wraps) {
            Toggle(isOn: isOn) { EmptyView() }
                .toggleStyle(.kithInk)
                .labelsHidden()
                .accessibilityLabel(title)
        }
    }
}
