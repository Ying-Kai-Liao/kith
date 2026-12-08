import KithKit
import SwiftUI

/// Kith's done mark: a plain line checkmark in muted grey, sized by the surrounding text. Never
/// green (green is for diff + lines, signed deltas and good-tone facts); a failure stays red.
public struct DoneMark: View {
    var label: String = "Done"
    public init(label: String = "Done") { self.label = label }
    public var body: some View {
        Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Palette.muted).accessibilityLabel(label)
    }
}
