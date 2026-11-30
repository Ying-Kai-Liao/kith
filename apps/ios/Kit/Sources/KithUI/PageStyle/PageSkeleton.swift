import KithKit
import SwiftUI

/// Placeholder rows while a list loads, shaped like `PageRow`. The pulse is a phase animation on the content,
/// never a repeating animation on a container (the Spinner bug).
public struct PageSkeleton: View {
    var rows = 4

    public init(rows: Int = 4) { self.rows = rows }

    public var body: some View {
        PageGrid {
            ForEach(0..<rows, id: \.self) { _ in
                HStack(spacing: 14) {
                    RoundedRectangle(cornerRadius: 12, style: .continuous).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: 8) {
                        Capsule().frame(width: 120, height: 12)
                        Capsule().frame(width: 190, height: 10)
                    }
                    Spacer()
                }
                .foregroundStyle(Palette.bubbleAgent)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
            }
        }
        .phaseAnimator([1.0, 0.5]) { content, opacity in
            content.opacity(opacity)
        } animation: { _ in
            .easeInOut(duration: 0.9)
        }
        .accessibilityHidden(true)
    }
}
