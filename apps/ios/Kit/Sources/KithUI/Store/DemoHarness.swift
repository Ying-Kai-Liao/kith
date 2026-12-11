#if DEBUG
import Foundation
import KithKit

/// Fixed accounts and backups for the `agent-accounts` and `agent-backups` demo shots; nothing connects.
enum DemoHarness {
    private static func decode<T: Decodable>(_ json: [String: Any]) -> T? {
        (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
    }

    private static var inAnHour: Double { (Date().timeIntervalSince1970 + 3600) * 1000 }

    /// The accounts page, when the demo asks for it.
    static var accounts: HarnessAccounts? {
        guard DemoScreens.name == "agent-accounts" else { return nil }
        let json: [String: Any] = [
            "policy": "fill", "crossHarness": false,
            "accounts": [
                ["id": "claude", "inSet": true, "order": 0, "status": "ready", "ready": true,
                 "usage": ["windows": [["name": "5 h", "percent": 62.0], ["name": "Week", "percent": 31.0]]]],
                ["id": "claude:work", "inSet": true, "order": 1, "status": "out", "ready": false, "outUntil": inAnHour, "reason": "rate_limit"],
                ["id": "codex:deep", "inSet": false, "status": "signed_out", "ready": false, "fix": "codex login"],
            ],
            "agents": [
                "coder": ["harness": "claude", "order": ["claude", "claude:work"], "candidates": ["claude"], "allOut": false, "crossHarness": false],
                "ada": ["harness": "claude", "order": ["claude:work"], "candidates": [String](), "allOut": true, "crossHarness": false],
            ],
        ]
        return decode(json)
    }

    /// The backups page, when the demo asks for it.
    static var backups: Backups? {
        guard DemoScreens.name == "agent-backups" || DemoScreens.name == "agent-accounts" else { return nil }
        let json: [String: Any] = [
            "global": ["codex", "claude:work"],
            "agents": [String: [String]](),
            "entries": [
                ["id": "claude", "ready": true],
                ["id": "codex", "ready": true],
                ["id": "claude:work", "ready": true, "outUntil": inAnHour, "reason": "rate_limit"],
            ],
            "main": ["global": "claude", "agents": [String: Any]()],
        ]
        return decode(json)
    }
}
#endif
