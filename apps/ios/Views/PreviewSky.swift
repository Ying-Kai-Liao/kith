import KithKit
import SwiftUI

/// The soft wallpaper behind a page's preview block (board v5 `--a-sky`): the widget on the Widgets page, the
/// chat bubbles on Display.
struct PreviewSky<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        content
            .frame(maxWidth: .infinity)
            .background(
                LinearGradient(colors: [Color(light: 0xCFE0FB, dark: 0x252E4A), Color(light: 0xE4D8F7, dark: 0x2E2748), Color(light: 0xFBDCCB, dark: 0x3A2B3B)],
                               startPoint: .topLeading, endPoint: .bottomTrailing)
            )
            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
}
