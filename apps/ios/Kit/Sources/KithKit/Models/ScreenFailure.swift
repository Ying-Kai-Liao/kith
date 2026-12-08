import Foundation

public enum ScreenFailure {
    /// What the failed screen overlay says. A current host already words relay trouble for the person; an older one
    /// passes the cloud's raw refusal through, which is turned into the same advice here.
    public static func reason(for error: Error) -> String {
        let message = error.localizedDescription
        if message.contains("screenRelayUnavailable") || message.contains("relay is not configured") {
            return "Viewing the screen away from the Mac's network isn't available yet. Join the same Wi-Fi as the Mac to view it."
        }
        if message.contains("the Kith cloud refused") || message.contains("the Kith cloud is unreachable") {
            return "Couldn't open the screen from here. Try again, or join the same Wi-Fi as the Mac."
        }
        return message
    }
}
