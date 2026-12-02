import Foundation

/// Which topics an agent is working on right now, for the live line under a Work row. The host's `workItems` carries no
/// run state, so it is read from where each working agent says it is (`workingLanes`) and the topic its thread's root
/// entry is filed under. A lane in a chat's main lane has no thread, so it names no topic.
public enum WorkLive {
    /// topic id to the agents (bot ids) working in it, each once.
    public static func topics(bots: [Bot], root: (_ chat: String, _ thread: String) -> Entry?) -> [String: [String]] {
        var out: [String: [String]] = [:]
        for bot in bots {
            for lane in bot.workingLanes ?? [] {
                guard let thread = lane.thread, let topic = root(lane.chat, thread)?.topicId else { continue }
                if !(out[topic]?.contains(bot.id) ?? false) { out[topic, default: []].append(bot.id) }
            }
        }
        return out
    }

    /// "mira is working", "otto and mira are working", "otto, mira and juno are working".
    public static func line(_ names: [String]) -> String {
        switch names.count {
        case 0: return ""
        case 1: return "\(names[0]) is working"
        case 2: return "\(names[0]) and \(names[1]) are working"
        default: return "\(names.dropLast().joined(separator: ", ")) and \(names[names.count - 1]) are working"
        }
    }
}
