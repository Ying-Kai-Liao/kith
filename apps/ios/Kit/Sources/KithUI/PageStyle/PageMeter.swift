import KithKit
import SwiftUI

/// A row that spends something: a 46 pt picture, the title with its value on the same line, a 6 pt bar and an
/// optional detail. The bar turns attention colour from 80% (or when the caller says so). KithKit's `UsageBar`
/// is the widgets' version of the same idea; this one sits in the page kit.
public struct PageMeterRow<Picture: View>: View {
    let title: String
    let value: String
    let fraction: Double
    var detail: String?
    var attention = false
    @ViewBuilder let picture: Picture

    public init(title: String, value: String, fraction: Double, detail: String? = nil, attention: Bool = false, @ViewBuilder picture: () -> Picture) {
        self.title = title
        self.value = value
        self.fraction = fraction
        self.detail = detail
        self.attention = attention
        self.picture = picture()
    }

    private var clamped: Double { min(max(fraction, 0), 1) }
    private var warn: Bool { attention || fraction >= 0.8 }

    public var body: some View {
        HStack(spacing: 14) {
            picture.frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                    Spacer(minLength: 8)
                    Text(value).font(.subheadline.monospacedDigit()).foregroundStyle(Palette.secondary).lineLimit(1)
                }
                GeometryReader { proxy in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Palette.line)
                        Capsule().fill(warn ? Palette.attention : Palette.text).frame(width: proxy.size.width * clamped)
                    }
                }
                .frame(height: 6)
                .padding(.top, 6)
                if let detail {
                    Text(detail).font(.footnote).foregroundStyle(warn ? Palette.attention : Palette.secondary).lineLimit(1)
                        .padding(.top, 3)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue([value, detail].compactMap { $0 }.joined(separator: ", "))
    }
}

/// A routine's time as a tile: a big time over a small day or unit ("8:00" over "WEEKDAYS"). 46 pt in rows, 64 pt
/// as a page picture. `dimmed` (a paused routine) takes both lines to `dimmedText`; the fill stays.
public struct TimeTile: View {
    let big: String
    let top: String
    var size: CGFloat = 46
    var dimmed = false

    public init(big: String, top: String, size: CGFloat = 46, dimmed: Bool = false) {
        self.big = big
        self.top = top
        self.size = size
        self.dimmed = dimmed
    }

    public var body: some View {
        VStack(spacing: size * 0.02) {
            // Room at the sides so a long day ("MON-FRI") shrinks instead of touching the tile's edge. Only the top
            // line scales: the times stay one size, "17:00" no smaller than "8:00".
            Text(top).font(.system(size: size * 0.22, weight: .semibold)).textCase(.uppercase).tracking(size * 0.22 * 0.04)
                .foregroundStyle(dimmed ? Palette.dimmedText : Palette.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.6)
                .padding(.horizontal, size * 0.1)
            Text(big).font(.system(size: size * 0.31, weight: .semibold).monospacedDigit())
                .foregroundStyle(dimmed ? Palette.dimmedText : Palette.text)
                .lineLimit(1)
        }
        .frame(width: size, height: size)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: size * 0.26, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(top) \(big)")
    }
}
