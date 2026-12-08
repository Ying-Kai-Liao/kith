import Foundation
import Testing
@testable import KithKit

struct ScreenAccessTests {
    @Test func oldHostScreenStatusStillDecodes() throws {
        let state = try JSONDecoder().decode(ScreenState.self, from: Data("{\"enabled\":true}".utf8))
        #expect(state.permissionApp == nil)
        #expect(!state.available)
        #expect(state.accessGuidance.contains("Settings → Computer access"))
    }

    @Test func guidanceUsesTheActualPermissionAppAndPlatform() {
        var state = ScreenState()
        state.enabled = true
        state.connected = true
        state.permissionApp = "KithDevScreen"
        #expect(state.accessGuidance.contains("KithDevScreen"))
        state.capture = true
        #expect(state.available)
        #expect(!state.controlReady)
        #expect(state.accessGuidance.contains("Device Control and Data Access"))
        state.platform = "linux"
        #expect(state.accessGuidance.contains("system sharing dialog"))
        state.platform = "windows"
        #expect(state.accessGuidance.contains("not available on Windows"))
        state.computerUse = true
        #expect(state.controlReady)
    }

    @Test func relayRefusalsFromOlderHostsBecomeAdvice() {
        struct Raw: LocalizedError { var errorDescription: String? }
        let raw = Raw(errorDescription: "the Kith cloud refused (503 screenRelayUnavailable): Remote screen relay is not configured on this cloud.")
        let text = ScreenFailure.reason(for: raw)
        #expect(text.contains("same Wi-Fi"))
        #expect(!text.contains("503"))
        let off = Raw(errorDescription: "Remote screen is turned off on this computer.")
        #expect(ScreenFailure.reason(for: off) == "Remote screen is turned off on this computer.")
    }
}
