import SwiftUI

// The routines switch in the share sheet and on the one-share page (designer's spec, spec-routines-switch). Turning it
// off doesn't ask: on brings everything back.

/// "Routines for Ben" with its ink switch, then what is stopped and what went wrong.
public struct GuestRoutinesToggle: View {
    let personName: String
    let isOn: Bool
    var enabled = true
    var stopped: String?
    var error: String?
    let set: (Bool) -> Void

    public init(personName: String, isOn: Bool, enabled: Bool = true, stopped: String? = nil, error: String? = nil,
                set: @escaping (Bool) -> Void) {
        self.personName = personName
        self.isOn = isOn
        self.enabled = enabled
        self.stopped = stopped
        self.error = error
        self.set = set
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            SettingToggleRow(GuestRoutineWords.title(personName), subtitle: GuestRoutineWords.line, icon: "clock",
                             isOn: Binding(get: { isOn }, set: { set($0) }), wraps: true)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(GuestRoutineWords.title(personName))
                .accessibilityValue(isOn ? "On" : "Off")
                .accessibilityHint(GuestRoutineWords.line)
                .accessibilityAddTraits(.isToggle)
                .accessibilityAction { set(!isOn) }
                .disabled(!enabled)
            if let error { PageErrorLine(error) }
            if let stopped { PageFooter(stopped) }
        }
    }
}
