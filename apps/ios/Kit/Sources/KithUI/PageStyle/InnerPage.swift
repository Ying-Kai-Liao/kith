import KithKit
import SwiftUI

/// The one shell for a page a row or card pushes (DESIGN.md, "Inner pages"): the identity header scrolls with the
/// content, and the bar holds only Back (or Close on a sheet's first page) and, at most, a menu or a busy orb.
/// The bar never carries a title; the title lives in the header. `.refreshable` on the page passes through.
public struct InnerPage<Picture: View, Context: View, Actions: View, Trailing: View, Content: View>: View {
    let title: String
    let root: Bool
    @ViewBuilder let picture: Picture
    @ViewBuilder let context: Context
    @ViewBuilder let actions: Actions
    @ViewBuilder let trailing: Trailing
    @ViewBuilder let content: Content
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dismissModal) private var dismissModal

    public init(
        _ title: String,
        root: Bool = false,
        @ViewBuilder picture: () -> Picture,
        @ViewBuilder context: () -> Context,
        @ViewBuilder actions: () -> Actions,
        @ViewBuilder trailing: () -> Trailing,
        @ViewBuilder content: () -> Content
    ) {
        self.title = title
        self.root = root
        self.picture = picture()
        self.context = context()
        self.actions = actions()
        self.trailing = trailing()
        self.content = content()
    }

    public var body: some View {
        PageScroll {
            IdentityHeader(name: title, top: 0) { picture } context: { context } actions: { actions }
            content
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ScreenHeader {
                if !root { BackButton { dismiss() } }
            } title: {
                EmptyView()
            } trailing: {
                trailing
                if root {
                    IconButton("Close", systemImage: "xmark") { dismissModal() }
                        .keyboardShortcut(.cancelAction)
                }
            }
            .background(Palette.background)
        }
        .hidesSystemNavigationBar()
    }
}

extension InnerPage where Actions == EmptyView {
    public init(
        _ title: String,
        root: Bool = false,
        @ViewBuilder picture: () -> Picture,
        @ViewBuilder context: () -> Context,
        @ViewBuilder trailing: () -> Trailing,
        @ViewBuilder content: () -> Content
    ) {
        self.init(title, root: root, picture: picture, context: context, actions: { EmptyView() }, trailing: trailing, content: content)
    }
}

extension InnerPage where Trailing == EmptyView {
    public init(
        _ title: String,
        root: Bool = false,
        @ViewBuilder picture: () -> Picture,
        @ViewBuilder context: () -> Context,
        @ViewBuilder actions: () -> Actions,
        @ViewBuilder content: () -> Content
    ) {
        self.init(title, root: root, picture: picture, context: context, actions: actions, trailing: { EmptyView() }, content: content)
    }
}

extension InnerPage where Actions == EmptyView, Trailing == EmptyView {
    public init(
        _ title: String,
        root: Bool = false,
        @ViewBuilder picture: () -> Picture,
        @ViewBuilder context: () -> Context,
        @ViewBuilder content: () -> Content
    ) {
        self.init(title, root: root, picture: picture, context: context, actions: { EmptyView() }, trailing: { EmptyView() }, content: content)
    }
}

/// The context line for one computer's data: the host's name, or a menu to switch when there are several.
/// The caller lists the computers worth picking (online or current) and supplies `pick`.
public struct ComputerContextMenu: View {
    let hostName: String
    let computers: [Computer]
    let pick: (ComputerID) -> Void

    public init(hostName: String, computers: [Computer], pick: @escaping (ComputerID) -> Void) {
        self.hostName = hostName
        self.computers = computers
        self.pick = pick
    }

    public var body: some View {
        if computers.count < 2 {
            PageContextLine(hostName)
        } else {
            PageContextMenu(text: hostName) {
                ForEach(computers) { computer in
                    Button(computer.name) { pick(computer.id) }
                }
            }
        }
    }
}

/// A rare or destructive action at the end of a page: centred text on the 46 pt row press, danger when destructive.
public struct PageEndButton: View {
    let title: String
    let role: ButtonRole?
    let action: () -> Void

    public init(_ title: String, role: ButtonRole? = nil, action: @escaping () -> Void) {
        self.title = title
        self.role = role
        self.action = action
    }

    public var body: some View {
        Button(role: role, action: action) {
            Text(title).font(.body.weight(.medium)).foregroundStyle(role == .destructive ? Palette.danger : Palette.text)
                .frame(maxWidth: .infinity, minHeight: 46)
                .contentShape(Rectangle())
        }
        .buttonStyle(PageRowPressStyle())
    }
}
