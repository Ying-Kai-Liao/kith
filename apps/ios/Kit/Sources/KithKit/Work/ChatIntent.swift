import Foundation

/// Visible instructions only. Access and approval rules still belong to the host.
public enum ChatIntent: String, CaseIterable, Sendable {
    case ask = "Ask", plan = "Plan", team = "Team"

    public var instruction: String {
        switch self {
        case .ask: ""
        case .plan: "Propose a plan first. Do not execute it or change files. Wait for my approval."
        case .team: "Propose a team for this goal. Include a lead, roles, dependencies and how to verify the result. Wait for my approval before delegating or making changes."
        }
    }

    public func compose(_ text: String) -> String {
        guard self != .ask, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return text }
        return instruction + "\n\n" + text
    }

    public static func target(_ entries: [Entry], thread: String?) -> String? {
        entries.last { $0.kind == "user" && $0.data.status == "sent" && ($0.isTask ? $0.id : $0.threadId) == thread }?.id
    }
}

public enum ChatDelivery: Codable, Hashable, Sendable {
    case queue
    case steer(String)
}

/// Keep the audience stable as other agents reply. Retries reuse the original nonce per recipient.
public struct RoomDraft: Codable, Equatable, Sendable {
    public private(set) var text = ""
    public private(set) var tags: [String] = []
    public private(set) var nonces: [String: String] = [:]
    private var swapped = false

    public init() {}

    public func recipients(defaultTag: String?) -> [String] {
        tags.isEmpty ? defaultTag.map { [$0] } ?? [] : tags
    }

    public mutating func edit(_ value: String, defaultTag: String?) {
        guard value != text else { return }
        text = value
        nonces.removeAll()
        if text.isEmpty && !swapped { tags = [] }
        if !text.isEmpty && tags.isEmpty { tags = recipients(defaultTag: defaultTag) }
    }

    public mutating func pick(_ id: String, defaultTag: String?, adding: Bool = false) {
        let picked = RoomSend.pick(id, tags: recipients(defaultTag: defaultTag), swapped: swapped || adding)
        tags = picked.tags
        swapped = true
        nonces = nonces.filter { tags.contains($0.key) }
    }

    public mutating func replace(with id: String) {
        tags = [id]
        swapped = true
        nonces = nonces.filter { $0.key == id }
    }

    public mutating func begin() {
        for id in tags where nonces[id] == nil { nonces[id] = UUID().uuidString }
    }

    public mutating func delivered(_ id: String) {
        tags.removeAll { $0 == id }
        nonces[id] = nil
        if tags.isEmpty { self = RoomDraft() }
    }
}
