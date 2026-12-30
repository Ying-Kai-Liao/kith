import KithKit
import SwiftUI
import UIKit

/// One row of a conversation: a message, a separator, the working indicator…
struct ConversationRow {
    let id: String
    /// The reader's own message (`BotStore.isOwnMessage`): a new one brings the list back down to it.
    var isOwnMessage = false
    /// A line that hangs under a message (working, catch up, a stop line, the photo line): it never counts as the newest one.
    var trails = false
    /// The photo line: it comes and goes without animation.
    var isAside = false
    let content: AnyView

    init(_ id: String, isOwnMessage: Bool = false, trails: Bool = false, isAside: Bool = false, @ViewBuilder content: () -> some View) {
        self.id = id
        self.isOwnMessage = isOwnMessage
        self.trails = trails
        self.isAside = isAside
        self.content = AnyView(content())
    }

    /// Whether this update brings a reader who scrolled up back down: the newest message is their own and was not in the
    /// list before (`had`). Anyone else's stays below, and an own one that is newest again (a line under it went) is old.
    static func bringsDown(_ rows: [ConversationRow], had: Set<String>) -> Bool {
        rows.last { !$0.trails }.map { $0.isOwnMessage && !had.contains($0.id) } ?? false
    }
}

/// A conversation's scrolling list, in UIKit (a collection view of hosted SwiftUI rows): only
/// the rows on screen exist, and a changed row re-renders alone. It opens at the newest
/// message and follows it (`following`) as messages arrive and replies grow. Scrolling away
/// stops following, so the text being read stays put (rows going in above keep it in place);
/// scrolling back to the end resumes it. Content runs under the bars and the composer
/// (what lies outside the safe area becomes the list's insets).
struct ConversationList: View {
    let rows: [ConversationRow]
    @Binding var following: Bool
    /// The reader started dragging the list.
    var onUserScroll: (() -> Void)?
    /// Changes when rows change height in place (a reply folding or opening): the list keeps the first visible row where it is.
    var keepPlace = 0
    /// A pinch ended with this scale (below 1 pinching in, above 1 spreading); the answer says what it did, so the list
    /// can settle (or bounce at a limit). Never begins while the list is scrolling.
    var onPinch: ((CGFloat) -> GistSetting.Pinch)?
    /// A row to scroll to and flash once (a search result's message); `focused` is called when it has.
    var focus: String?
    var focused: (() -> Void)?
    /// The reader scrolled up near the top: time to bring in earlier messages.
    var nearTop: (() -> Void)?
    /// Letting go of a full pull past the top: the force refresh, its indicator held until it returns.
    var refresh: (() async -> Void)?
    @State private var pull = PullToRefresh()
    /// The reader is more than a screen above the newest message: only then does the jump arrow show (designer, #1474).
    @State private var farFromEnd = false
    /// The safe area (under the bars, above the composer and the keyboard) and the whole screen.
    @State private var safeFrame = CGRect.zero
    @State private var fullFrame = CGRect.zero

    var body: some View {
        ZStack {
            GeometryReader { _ in
                Color.clear.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { fullFrame = $0 }
            }
            .ignoresSafeArea()
            // The list itself stays inside the safe area (so its rows never see one) and
            // reaches out past it.
            ConversationCollection(rows: rows, following: $following, farFromEnd: $farFromEnd, onUserScroll: onUserScroll, keepPlace: keepPlace, onPinch: onPinch, focus: focus, focused: focused, nearTop: nearTop, refresh: refresh, pull: pull,
                                   outsets: UIEdgeInsets(top: max(0, safeFrame.minY - fullFrame.minY), left: 0,
                                                         bottom: max(0, fullFrame.maxY - safeFrame.maxY), right: 0))
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { safeFrame = $0 }
        }
        .overlay(alignment: .top) {
            if refresh != nil { PullIndicator(pull: pull).padding(.top, 8) }
        }
        .overlay(alignment: .bottom) {
            JumpToLatest(visible: !following && farFromEnd && !rows.isEmpty) { following = true }
        }
    }
}

private struct ConversationCollection: UIViewRepresentable {
    let rows: [ConversationRow]
    @Binding var following: Bool
    @Binding var farFromEnd: Bool
    let onUserScroll: (() -> Void)?
    let keepPlace: Int
    let onPinch: ((CGFloat) -> GistSetting.Pinch)?
    let focus: String?
    let focused: (() -> Void)?
    let nearTop: (() -> Void)?
    let refresh: (() async -> Void)?
    let pull: PullToRefresh
    /// How far past its frame the list reaches: under the bars, the composer and the keyboard.
    let outsets: UIEdgeInsets

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> ConversationContainer {
        let view = ConversationContainer(list: context.coordinator.makeView())
        context.coordinator.update(self, context: context)
        return view
    }

    func updateUIView(_ view: ConversationContainer, context: Context) {
        context.coordinator.update(self, context: context)
    }

    @MainActor final class Coordinator: NSObject, UICollectionViewDelegate, UIGestureRecognizerDelegate {
        private var view: ConversationCollectionView!
        private var dataSource: UICollectionViewDiffableDataSource<Int, String>!
        private var contents: [String: AnyView] = [:]
        private var environment = EnvironmentValues()
        private var parent: ConversationCollection?
        /// What the list is telling `following` (it reaches the binding after the update).
        private var pending: Bool?
        private var lastId: String?
        private var asides: Set<String> = []
        private var revealed: String?
        private var lastOffset: CGFloat = 0
        private var reduceMotion = false
        private var keptPlace = 0
        /// Where the fingers are (content coordinates): the row under them stays put while folds change height.
        private var pinchAnchorY: CGFloat?

        func makeView() -> ConversationCollectionView {
            let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(80))
            let group = NSCollectionLayoutGroup.vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)])
            let section = NSCollectionLayoutSection(group: group)
            section.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0)
            let view = ConversationCollectionView(frame: .zero, collectionViewLayout: ConversationLayout(section: section))
            view.backgroundColor = .clear
            view.contentInsetAdjustmentBehavior = .never
            view.showsVerticalScrollIndicator = false
            view.showsHorizontalScrollIndicator = false
            view.alwaysBounceVertical = true
            view.keyboardDismissMode = .interactive
            view.allowsSelection = false
            view.delegate = self
            view.laidOut = { [weak self] in self?.reportDistance() }
            if #available(iOS 26, *) { view.topEdgeEffect.style = .soft }
            // Tapping the conversation puts the keyboard away; the rows still get the tap.
            let tap = UITapGestureRecognizer(target: view, action: #selector(UIView.endEditing(_:)))
            tap.cancelsTouchesInView = false
            view.addGestureRecognizer(tap)
            let pinch = UIPinchGestureRecognizer(target: self, action: #selector(pinched(_:)))
            pinch.delegate = self
            view.addGestureRecognizer(pinch)

            let cell = UICollectionView.CellRegistration<UICollectionViewCell, String> { [weak self] cell, _, id in
                guard let self else { return }
                cell.backgroundConfiguration = .clear()
                cell.contentConfiguration = UIHostingConfiguration {
                    ConversationCell(content: contents[id] ?? AnyView(EmptyView()))
                        .environment(\.self, environment)
                        // A reused cell starts fresh (no state carried over from another row).
                        .id(id)
                }
                .margins(.all, 0)
            }
            dataSource = UICollectionViewDiffableDataSource(collectionView: view) { view, indexPath, id in
                view.dequeueConfiguredReusableCell(using: cell, for: indexPath, item: id)
            }
            self.view = view
            return view
        }

        func update(_ parent: ConversationCollection, context: Context) {
            self.parent = parent
            environment = context.environment
            reduceMotion = context.environment.accessibilityReduceMotion
            var seen = Set<String>()
            // A repeated id would crash the data source; the first one wins.
            let rows = parent.rows.filter { seen.insert($0.id).inserted }
            contents = Dictionary(rows.map { ($0.id, $0.content) }, uniquingKeysWith: { a, _ in a })

            // Reserve the offset before any snapshot or inset update can lay out the list.
            // Otherwise enabling following pins it to the end before the animation starts.
            let old = dataSource.snapshot().itemIdentifiers
            // A jump to a message (`focus`) still on its way wins: a room's first load ends on rows that are all new.
            let sent = lastId != nil && parent.focus == nil && ConversationRow.bringsDown(rows, had: Set(old))
            let jump = pending == nil && parent.following && !view.following
            if jump || sent { view.prepareToScrollToEnd(animated: !reduceMotion) }
            if let pending {
                if parent.following == pending { self.pending = nil }
            } else if parent.following != view.following {
                view.following = parent.following
            }
            if sent { setFollowing(true) }

            if let container = view.superview as? ConversationContainer, container.outsets != parent.outsets {
                animate(context.transaction.animation) {
                    container.outsets = parent.outsets
                    container.layoutIfNeeded()
                }
            }

            let ids = rows.map(\.id)
            var snapshot = NSDiffableDataSourceSnapshot<Int, String>()
            snapshot.appendSections([0])
            snapshot.appendItems(ids)
            // Rows that stay re-render with their new content (SwiftUI skips what didn't change).
            let kept = Set(old)
            snapshot.reconfigureItems(ids.filter(kept.contains))
            let first = lastId == nil
            lastId = rows.last?.id
            // Only an aside came or went: no motion for it.
            let aside = Set(rows.filter(\.isAside).map(\.id))
            let changed = asides.union(aside)
            let quiet = old != ids && old.filter { !changed.contains($0) } == ids.filter { !changed.contains($0) }
            asides = aside
            // Rows changed height in place (a fold): keep the reader's place, no animation.
            let resized = keptPlace != parent.keepPlace
            keptPlace = parent.keepPlace

            if resized, !first, !jump, !sent, !view.scrollingToEnd {
                applyResizing(snapshot)
            } else if old == ids || first || view.scrollingToEnd || jump || sent {
                dataSource.apply(snapshot, animatingDifferences: false)
            } else if quiet, view.following {
                dataSource.apply(snapshot, animatingDifferences: false)
                view.layoutIfNeeded()
                view.pinToEnd()
            } else if view.following, !reduceMotion {
                // New rows pop in as the list moves up to them, in one motion (Grok Bot's
                // 0.24 s ease-out).
                UIViewPropertyAnimator(duration: 0.24, controlPoint1: CGPoint(x: 0.23, y: 1),
                                       controlPoint2: CGPoint(x: 0.32, y: 1)) {
                    self.dataSource.apply(snapshot, animatingDifferences: true)
                    self.view.layoutIfNeeded()
                    self.view.pinToEnd()
                }
                .startAnimation()
            } else {
                applyKeepingPlace(snapshot)
            }
            if jump || sent { view.scrollToEnd(animated: !reduceMotion) }
            if let focus = parent.focus, !jump, !sent { reveal(focus) } else if parent.focus == nil { revealed = nil }
        }

        /// Lands on a row a search result pointed at: the chat stops following the end, the row is centred and
        /// flashes once. Once per request; the owner clears it through `focused`.
        private func reveal(_ id: String) {
            guard revealed != id, let path = dataSource.indexPath(for: id) else { return }
            revealed = id
            view.cancelScrollingToEnd()
            setFollowing(false)
            view.layoutIfNeeded()
            view.scrollToItem(at: path, at: .centeredVertically, animated: false)
            DispatchQueue.main.async { [weak self] in
                self?.parent?.focused?()
                self?.view.layoutIfNeeded()
                // Rows were laid out at estimated heights when the first scroll ran (a chat just opened): centre again
                // now that they have their real ones, or the message lands off its place, even at the top.
                // A row near the end can't centre (the offset stops at the end), and the rows that scroll into view
                // below it then replace their estimated heights: the end moves down while the offset stays, so the last
                // row (an ask card) ends up under the composer. Repeat until the content stops growing.
                if let self {
                    for _ in 0..<4 {
                        guard let path = self.dataSource.indexPath(for: id) else { break }
                        let before = self.view.contentSize.height
                        self.view.scrollToItem(at: path, at: .centeredVertically, animated: false)
                        self.view.layoutIfNeeded()
                        if abs(self.view.contentSize.height - before) < 0.5 { break }
                    }
                }
                // The owner's `focused` re-renders the row (a reply it opens); a wash put on the cell before that is
                // wiped with the old content (the chat's shot showed none), so it goes on once the row has settled.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in
                    guard let self, let path = self.dataSource.indexPath(for: id), let cell = self.view.cellForItem(at: path) else { return }
                    cell.contentView.flash()
                    UIAccessibility.post(notification: .layoutChanged, argument: cell)
                }
            }
        }

        /// The chat follows the fingers with a slight scale (`FoldMotion.liveScale`); letting go commits, and it settles
        /// with a spring (a bounce at a limit). A new pinch takes over from wherever the settling is.
        @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
            switch pinch.state {
            case .began:
                let current = view.layer.presentation()?.transform.m11 ?? view.transform.a
                view.layer.removeAllAnimations()
                view.transform = CGAffineTransform(scaleX: current, y: current)
                pinchAnchorY = pinch.location(in: view).y
            case .changed:
                guard !reduceMotion else { return }
                let s = FoldMotion.liveScale(pinch.scale)
                view.transform = CGAffineTransform(scaleX: s, y: s)
            case .ended:
                let outcome = parent?.onPinch?(pinch.scale) ?? .none
                settleScale(after: outcome)
                // No fold changed: nothing will use the anchor.
                if outcome == .none || outcome == .atFoldLimit || outcome == .atOpenLimit { pinchAnchorY = nil }
            default:
                settleScale(after: .none)
                pinchAnchorY = nil
            }
        }

        private func settleScale(after outcome: GistSetting.Pinch) {
            guard !reduceMotion else {
                view.transform = .identity
                return
            }
            let limit = outcome == .atFoldLimit || outcome == .atOpenLimit
            UIView.animate(withDuration: limit ? 0.55 : 0.45, delay: 0, usingSpringWithDamping: limit ? 0.35 : 0.85,
                           initialSpringVelocity: 0, options: [.allowUserInteraction, .beginFromCurrentState]) { [view] in
                view?.transform = .identity
            }
        }

        /// The pinch does not begin while the list is being dragged or coasting, and runs beside the scroll's own pan.
        func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            guard gestureRecognizer is UIPinchGestureRecognizer else { return true }
            return !(view.isDragging || view.isDecelerating || view.scrollingToEnd)
        }

        func gestureRecognizer(_ a: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith b: UIGestureRecognizer) -> Bool { true }

        /// Folds opened or closed: the heights change with a spring while the row under the fingers (or the first one on
        /// screen) stays where it is. Reduce Motion: a crossfade.
        private func applyResizing(_ snapshot: NSDiffableDataSourceSnapshot<Int, String>) {
            if reduceMotion {
                UIView.transition(with: view, duration: 0.2, options: [.transitionCrossDissolve, .allowUserInteraction]) {
                    self.applyKeepingPlace(snapshot)
                }
            } else {
                UIView.animate(withDuration: 0.42, delay: 0, usingSpringWithDamping: 0.86, initialSpringVelocity: 0,
                               options: [.allowUserInteraction, .beginFromCurrentState]) {
                    self.applyKeepingPlace(snapshot)
                    // The rows measure themselves here, inside the animation, so their heights move with it. Following
                    // the end, nothing else would lay the list out before the animation is over.
                    self.view.collectionViewLayout.invalidateLayout()
                    self.view.layoutIfNeeded()
                }
            }
            pinchAnchorY = nil
        }

        /// Rows going in or out above: the anchor row (the one under the fingers, else the first on screen) stays where it is.
        private func applyKeepingPlace(_ snapshot: NSDiffableDataSourceSnapshot<Int, String>) {
            let underFingers = pinchAnchorY.flatMap { view.indexPathForItem(at: CGPoint(x: view.bounds.midX, y: $0)) }
            let anchor = (underFingers ?? view.indexPathsForVisibleItems.min()).flatMap { path in
                dataSource.itemIdentifier(for: path).map { ($0, (view.layoutAttributesForItem(at: path)?.frame.minY ?? 0) - view.contentOffset.y) }
            }
            dataSource.apply(snapshot, animatingDifferences: false)
            guard !view.following, let (id, offset) = anchor, let path = dataSource.indexPath(for: id) else { return }
            view.layoutIfNeeded()
            if let frame = view.layoutAttributesForItem(at: path)?.frame {
                view.contentOffset.y = frame.minY - offset
            }
        }

        private func animate(_ animation: Animation?, _ changes: @escaping () -> Void) {
            if let animation, !reduceMotion {
                UIView.animate(animation, changes: changes)
            } else {
                changes()
            }
        }

        private func setFollowing(_ follow: Bool) {
            guard view.following != follow else { return }
            view.following = follow
            pending = follow
            // Not during SwiftUI's update of this view.
            DispatchQueue.main.async { [weak self] in self?.parent?.following = follow }
        }

        private func reportDistance() {
            guard let view else { return }
            let far = view.farFromEnd
            // Not during SwiftUI's update of this view.
            if far != parent?.farFromEnd { DispatchQueue.main.async { [weak self] in self?.parent?.farFromEnd = far } }
        }

        // MARK: scrolling

        func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
            view.cancelScrollingToEnd()
            parent?.onUserScroll?()
            lastOffset = scrollView.contentOffset.y
        }

        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            let y = scrollView.contentOffset.y
            defer { lastOffset = y }
            trackPull(scrollView)
            reportDistance()
            // Only the reader's own scrolling changes following; layout never does.
            guard scrollView.isTracking || scrollView.isDecelerating else { return }
            setFollowing(view.followingAfterScroll(from: lastOffset))
            if !view.following, y + scrollView.adjustedContentInset.top < scrollView.bounds.height / 2 {
                parent?.nearTop?()
            }
        }

        func scrollViewWillEndDragging(_ scrollView: UIScrollView, withVelocity velocity: CGPoint,
                                       targetContentOffset: UnsafeMutablePointer<CGPoint>) {
            guard let parent, let refresh = parent.refresh, parent.pull.progress >= 1, !parent.pull.refreshing,
                  let container = view.superview as? ConversationContainer else { return }
            // The chat eases back to just below the indicator and stays there while it turns. UIKit's
            // own bounce would fight the new inset (and snapshots applied meanwhile clamp it), so it's
            // stopped and the chat is moved here instead.
            targetContentOffset.pointee = scrollView.contentOffset
            parent.pull.refreshing = true
            container.hold = PullToRefresh.hold
            container.layoutIfNeeded()
            DispatchQueue.main.async { [self] in
                view.setContentOffset(view.contentOffset, animated: false)
                animate(PullToRefresh.settle) { [view] in
                    guard let view else { return }
                    view.contentOffset.y = -view.adjustedContentInset.top
                }
                settle()
            }
            Task { await finishRefresh(refresh, pull: parent.pull, container: container) }
        }

        func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
            // Past the top isn't a resting place: the bounce (or a refresh) settles it.
            if !decelerate, scrollView.contentOffset.y >= -scrollView.adjustedContentInset.top { settle() }
        }

        func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
            settle()
        }

        func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
            view.cancelScrollingToEnd()
            setFollowing(false)
            return true
        }

        func scrollViewDidScrollToTop(_ scrollView: UIScrollView) {
            parent?.nearTop?()
        }

        func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
            if view.following { view.pinToEnd() }
        }

        /// Long enough to read as a refresh even when the link comes back at once; then the chat
        /// eases back up instead of jumping.
        private func finishRefresh(_ refresh: () async -> Void, pull: PullToRefresh, container: ConversationContainer) async {
            let start = ContinuousClock.now
            await refresh()
            try? await Task.sleep(until: start + .milliseconds(600))
            pull.refreshing = false
            pull.progress = 0
            animate(PullToRefresh.settle) { [view] in
                container.hold = 0
                container.layoutIfNeeded()
                guard let view else { return }
                let top = -view.adjustedContentInset.top
                if view.contentOffset.y < top { view.contentOffset.y = top }
            }
            settle()
        }

        /// The ring follows the pull past the top; a tap of feedback says letting go will refresh.
        private func trackPull(_ scrollView: UIScrollView) {
            guard let pull = parent?.pull, parent?.refresh != nil, !pull.refreshing else { return }
            let distance = -(scrollView.contentOffset.y + scrollView.adjustedContentInset.top)
            let progress = min(max(distance / PullToRefresh.distance, 0), 1)
            guard progress != pull.progress else { return }
            if progress == 1, scrollView.isTracking { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
            pull.progress = progress
        }

        /// The reader stopped scrolling: resting at the end follows again; anywhere else stays put.
        private func settle() {
            setFollowing(view.endOffset - view.contentOffset.y < ConversationCollectionView.nearEnd)
            if view.following { view.pinToEnd() }
        }
    }
}

/// A row going in rises into place from slightly below and smaller (Grok Bot's message pop).
private final class ConversationLayout: UICollectionViewCompositionalLayout {
    private var inserted = Set<IndexPath>()

    override func prepare(forCollectionViewUpdates updateItems: [UICollectionViewUpdateItem]) {
        super.prepare(forCollectionViewUpdates: updateItems)
        inserted = Set(updateItems.filter { $0.updateAction == .insert }.compactMap(\.indexPathAfterUpdate))
    }

    override func finalizeCollectionViewUpdates() {
        super.finalizeCollectionViewUpdates()
        inserted = []
    }

    override func initialLayoutAttributesForAppearingItem(at itemIndexPath: IndexPath) -> UICollectionViewLayoutAttributes? {
        let attributes = super.initialLayoutAttributesForAppearingItem(at: itemIndexPath)
        guard inserted.contains(itemIndexPath), let attributes = attributes?.copy() as? UICollectionViewLayoutAttributes
        else { return attributes }
        attributes.alpha = 0
        attributes.transform = CGAffineTransform(translationX: 0, y: 12).scaledBy(x: 0.94, y: 0.94)
        return attributes
    }
}

/// Holds the list inside the safe area and lets it reach past it by `outsets`, which become
/// its content insets: rows scroll under the bars and the composer but never get a safe area
/// of their own (a row taking one as padding near an edge would resize itself as it moves).
private final class ConversationContainer: UIView {
    let list: ConversationCollectionView
    var outsets = UIEdgeInsets.zero {
        didSet { if outsets != oldValue { setNeedsLayout() } }
    }
    /// Extra room above the rows while a pull refreshes.
    var hold: CGFloat = 0 {
        didSet { if hold != oldValue { setNeedsLayout() } }
    }

    init(list: ConversationCollectionView) {
        self.list = list
        super.init(frame: .zero)
        addSubview(list)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override func layoutSubviews() {
        super.layoutSubviews()
        list.frame = bounds.inset(by: UIEdgeInsets(top: -outsets.top, left: 0, bottom: -outsets.bottom, right: 0))
        let insets = UIEdgeInsets(top: outsets.top + hold, left: 0, bottom: outsets.bottom, right: 0)
        if list.contentInset != insets {
            list.contentInset = insets
            list.verticalScrollIndicatorInsets = outsets
            if list.following { list.pinToEnd() }
        }
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        list.frame.contains(point)
    }
}

private struct ConversationCell: View {
    let content: AnyView

    var body: some View {
        content
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Scrolled away from the newest messages: a round button back down to them.
struct JumpToLatest: View {
    let visible: Bool
    let action: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            if visible {
                Button("Jump to latest", systemImage: "arrow.down", action: action)
                    .labelStyle(.iconOnly)
                    .buttonStyle(IconButtonStyle())
                    .frosted(in: Circle())
                    .shadow(color: .black.opacity(0.12), radius: 10, y: 3)
                    .help("Jump to latest")
                    .padding(.bottom, 8)
                    .transition(.scale(scale: 0.8).combined(with: .opacity))
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: visible)
    }
}
