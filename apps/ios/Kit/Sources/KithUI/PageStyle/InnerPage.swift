import KithKit
import SwiftUI

/// The one shell for a page a row or card pushes (DESIGN.md, "Inner pages", board v5): the identity header scrolls
/// with the content, and the bar holds only Back (named for the previous page: "‹ You") and at most one action at
/// the right: a create "+", a ••• menu, a busy orb, or Close on a sheet's first page. The bar never carries a
/// title; the title lives in the header, 16 pt under the bar. Under the header, in order: the summary line, the
/// problem alert, the action pills. The red end button goes last, in the content.
///
/// The three required slots are the init's; the rest are chained: `InnerPage(...) { }.summary { }.actions { }`.
/// `.refreshable` on the page passes through. `.onBack { }` replaces what Back does for a page swapped in by state
/// (nil keeps the environment's dismiss).
public struct InnerPage<Picture: View, Context: View, Content: View>: View {
    let title: String
    let root: Bool
    let back: String?
    let thing: Bool
    let create: (label: String, action: () -> Void)?
    @ViewBuilder let picture: Picture
    @ViewBuilder let context: Context
    @ViewBuilder let content: Content
    private var summarySlot: AnyView?
    private var actionsSlot: AnyView?
    private var alertSlot: AnyView?
    private var menuSlot: AnyView?
    private var trailingSlot: AnyView?
    private var backAction: (() -> Void)?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dismissModal) private var dismissModal

    /// - Parameters:
    ///   - back: the previous page's name for the Back button; nil keeps the bare chevron.
    ///   - thing: the page is about one thing: a 64 pt picture, 14 pt from the title.
    ///   - create: the page's one create action, drawn as a "+" bar button.
    public init(
        _ title: String,
        root: Bool = false,
        back: String? = nil,
        thing: Bool = false,
        create: (label: String, action: () -> Void)? = nil,
        @ViewBuilder picture: () -> Picture,
        @ViewBuilder context: () -> Context,
        @ViewBuilder content: () -> Content
    ) {
        self.title = title
        self.root = root
        self.back = back
        self.thing = thing
        self.create = create
        self.picture = picture()
        self.context = context()
        self.content = content()
    }

    /// The summary line under the title row, 16 pt down (a `SummaryRow`).
    public func summary<V: View>(@ViewBuilder _ view: () -> V) -> Self {
        var copy = self
        copy.summarySlot = AnyView(view())
        return copy
    }

    /// The action pills, 20 pt down, after any alert (a `PagePillPair`).
    public func actions<V: View>(@ViewBuilder _ view: () -> V) -> Self {
        var copy = self
        copy.actionsSlot = AnyView(view())
        return copy
    }

    /// A problem block, the first thing after the summary line, 20 pt down (a `PageAlert`).
    public func alert<V: View>(@ViewBuilder _ view: () -> V) -> Self {
        var copy = self
        copy.alertSlot = AnyView(view())
        return copy
    }

    /// The ••• menu at the right of the bar.
    public func menu<V: View>(@ViewBuilder _ view: () -> V) -> Self {
        var copy = self
        copy.menuSlot = AnyView(Menu { view() } label: { BarButtonLabel(systemImage: "ellipsis") }.accessibilityLabel("More"))
        return copy
    }

    /// The busy orb at the right of the bar, for a page whose data is loading or working.
    public func trailing<V: View>(@ViewBuilder _ view: () -> V) -> Self {
        var copy = self
        copy.trailingSlot = AnyView(view())
        return copy
    }

    /// What Back does when the page is swapped in by state rather than pushed (an agent sheet's sub-page): the
    /// environment's dismiss would close the whole sheet.
    public func onBack(_ action: (() -> Void)?) -> Self {
        var copy = self
        copy.backAction = action
        return copy
    }

    public var body: some View {
        PageScroll(top: 16) {
            VStack(alignment: .leading, spacing: 0) {
                IdentityHeader(name: title, top: 0, pictureGap: thing ? 14 : 10) { picture } context: { context }
                if let summarySlot { summarySlot.padding(.top, 16) }
                if let alertSlot { alertSlot.padding(.top, 20) }
                if let actionsSlot { actionsSlot.padding(.top, 20) }
            }
            content
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ScreenHeader {
                if !root { BackButton(label: back) { if let backAction { backAction() } else { dismiss() } } }
            } title: {
                EmptyView()
            } trailing: {
                // One item at most, in this order: Close on a sheet root, then create, menu, busy orb.
                if root {
                    BarButton("Close", systemImage: "xmark", prominent: false) { dismissModal() }
                        .keyboardShortcut(.cancelAction)
                } else if let create {
                    BarButton(create.label, systemImage: "plus", action: create.action)
                } else if let menuSlot {
                    menuSlot
                } else if let trailingSlot {
                    trailingSlot
                }
            }
            .background(Palette.background)
        }
        .hidesSystemNavigationBar()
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

/// A rare or destructive action at the end of a page: a panel-filled 48 pt button, danger text when destructive.
/// With `confirm` it asks first (every red button does) and runs `action` only on the destructive choice.
public struct PageEndButton: View {
    let title: String
    let role: ButtonRole?
    let confirm: (title: String, message: String, action: String)?
    let action: () -> Void
    @State private var asking: Bool

    /// `asking` opens the confirmation at once (screenshots of it).
    public init(_ title: String, role: ButtonRole? = nil, confirm: (title: String, message: String, action: String)? = nil, asking: Bool = false, action: @escaping () -> Void) {
        _asking = State(initialValue: asking)
        self.title = title
        self.role = role
        self.confirm = confirm
        self.action = action
    }

    public var body: some View {
        Button(role: role) {
            // One dialog however fast it is tapped: the state only goes true.
            if confirm != nil { asking = true } else { action() }
        } label: {
            Text(title).font(.body.weight(.medium)).foregroundStyle(role == .destructive ? Palette.danger : Palette.text)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        .buttonStyle(PressScale())
        // PageScroll's blocks are 28 apart; the end button sits 20 under the last one.
        .padding(.top, -8)
        .kithDialog(confirm?.title ?? "", isPresented: $asking, message: confirm?.message) {
            [DialogAction(confirm?.action ?? title, destructive: role == .destructive, action: action)]
        }
    }
}
