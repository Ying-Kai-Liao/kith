import Foundation

/// The host's `kithScheduleSave` answer: the agent's kith info read back (nil with `error` when kith refused), and the
/// id the job was saved under.
public struct KithScheduleSaved: Decodable, Sendable {
    public var info: KithInfo?
    public var error: String?
    public var fetchedAt: Int64?
    public var id: String?

    private enum CodingKeys: String, CodingKey { case info, error, fetchedAt, id }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        info = (try? c.decodeIfPresent(KithInfo.self, forKey: .info)) ?? nil
        error = (try? c.decodeIfPresent(String.self, forKey: .error)) ?? nil
        fetchedAt = (try? c.decodeIfPresent(Int64.self, forKey: .fetchedAt)) ?? nil
        id = (try? c.decodeIfPresent(String.self, forKey: .id)) ?? nil
    }

    /// The same answer as the info responses every other kith call gives.
    public var response: KithInfoResponse { KithInfoResponse(info: info, error: error, fetchedAt: fetchedAt) }
}

/// One entry of a job's run log (`kithScheduleRuns`). Only when it ran and how it went: never the run's steps.
public struct KithScheduleRun: Decodable, Hashable, Sendable, Identifiable {
    /// The job's local time as the log wrote it ("2026-11-30T09:00:00+11:00" or without a zone).
    public var at: String
    public var state: String?
    public var outcome: String?
    public var why: String?
    public var slot: String?
    /// When the run started and finished, in ms. The run log doesn't always say (old rows, runs still going): then nil.
    public var startedAt: Int64?
    public var finishedAt: Int64?

    public var id: String { slot ?? at }

    private enum CodingKeys: String, CodingKey { case at, state, status, outcome, why, slot, startedAt, createdAt, finishedAt }

    public init(at: String, state: String? = nil, outcome: String? = nil, why: String? = nil, slot: String? = nil,
                startedAt: Int64? = nil, finishedAt: Int64? = nil) {
        self.startedAt = startedAt
        self.finishedAt = finishedAt
        self.at = at
        self.state = state
        self.outcome = outcome
        self.why = why
        self.slot = slot
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        at = (try? c.decodeIfPresent(String.self, forKey: .at)) ?? ""
        state = ((try? c.decodeIfPresent(String.self, forKey: .state)) ?? nil) ?? ((try? c.decodeIfPresent(String.self, forKey: .status)) ?? nil)
        outcome = (try? c.decodeIfPresent(String.self, forKey: .outcome)) ?? nil
        why = (try? c.decodeIfPresent(String.self, forKey: .why)) ?? nil
        slot = (try? c.decodeIfPresent(String.self, forKey: .slot)) ?? nil
        startedAt = ((try? c.decodeIfPresent(Int64.self, forKey: .startedAt)) ?? nil) ?? ((try? c.decodeIfPresent(Int64.self, forKey: .createdAt)) ?? nil)
        finishedAt = (try? c.decodeIfPresent(Int64.self, forKey: .finishedAt)) ?? nil
    }

    /// When it ran, if the log's text reads as a time.
    public var date: Date? {
        if let d = KithDate.parse(at) { return d }
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        for format in ["yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd'T'HH:mm", "yyyy-MM-dd HH:mm:ss", "yyyy-MM-dd HH:mm"] {
            f.dateFormat = format
            if let d = f.date(from: at) { return d }
        }
        return nil
    }

    /// The result in one word: "Done", "Failed", "Running", "Skipped".
    public var word: String {
        let raw = [outcome, state].compactMap { $0 }.first { !$0.isEmpty } ?? "done"
        switch raw.lowercased() {
        case "ok", "done", "success", "succeeded", "finished", "completed": return "Done"
        case "error", "failed", "failure": return "Failed"
        default: return raw.prefix(1).uppercased() + raw.dropFirst()
        }
    }

    public var failed: Bool { word == "Failed" }

    /// Whether the run was stopped at its time limit.
    public var timedOut: Bool {
        let raw = [outcome, state].compactMap { $0 }.first { !$0.isEmpty }?.lowercased() ?? ""
        return raw == "timeout" || raw == "timed_out" || raw == "timed-out" || raw == "timedout"
    }

    /// How long it ran, when both ends are known.
    public var duration: TimeInterval? {
        guard let startedAt, let finishedAt, finishedAt >= startedAt else { return nil }
        return Double(finishedAt - startedAt) / 1000
    }

    /// The words at the end of a run's line (routines board R4): "Done in 2 min", "Failed", "Running", "Skipped · Mac asleep",
    /// "Stopped at 20 min". `limit` is the routine's time limit in seconds, for a run stopped at it. A run with no
    /// recorded end is plain "Done".
    public func resultText(limit: Int? = nil) -> String {
        if timedOut { return limit.map { "Stopped at " + Self.span(Double($0)) } ?? "Stopped at its time limit" }
        switch word {
        case "Done":
            guard let duration else { return "Done" }
            return "Done in " + Self.span(duration)
        case "Skipped": return "Skipped · Mac asleep"
        default: return word
        }
    }

    /// "40 s" under a minute, "2 min" (rounded, at least 1) under an hour, then "1 h 20 min" or "2 h".
    public static func span(_ seconds: TimeInterval) -> String {
        if seconds < 60 { return "\(max(1, Int(seconds.rounded()))) s" }
        let minutes = max(1, Int((seconds / 60).rounded()))
        if minutes < 60 { return "\(minutes) min" }
        let h = minutes / 60, m = minutes % 60
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }
}

struct KithScheduleRuns: Decodable, Sendable {
    var runs: [KithScheduleRun]

    private enum CodingKeys: String, CodingKey { case runs }
    private struct Skip: Decodable { init(from decoder: Decoder) throws {} }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        var out: [KithScheduleRun] = []
        if var items = try? c.nestedUnkeyedContainer(forKey: .runs) {
            while !items.isAtEnd {
                if let item = try? items.decode(KithScheduleRun.self) { out.append(item) } else { _ = try? items.decode(Skip.self) }
            }
        }
        runs = out
    }
}

public enum KithScheduleEdit {
    /// What an older host's unknown method turns into.
    public static let updateHost = "Update Kith on your Mac to edit routines"

    /// A job id from its name: `Morning summary` is `morning-summary`; nothing usable falls back to `routine-<random>`.
    public static func newId(name: String, random: () -> String = { String(UUID().uuidString.prefix(6)).lowercased() }) -> String {
        var slug = ""
        for scalar in name.lowercased().unicodeScalars {
            if scalar.isASCII, CharacterSet.alphanumerics.contains(scalar) { slug.unicodeScalars.append(scalar) }
            else if !slug.hasSuffix("-") { slug += "-" }
        }
        slug = String(slug.trimmingCharacters(in: CharacterSet(charactersIn: "-")).prefix(40))
            .trimmingCharacters(in: CharacterSet(charactersIn: "-"))
        return slug.isEmpty ? "routine-" + random() : slug
    }

    /// A host without the method answers 404 / "unknown method": say what to do instead of showing that.
    static func translate(_ error: Error) -> Error {
        KithScheduleListing.isUnknownMethod(error) ? ScheduleError(message: updateHost) : error
    }
}

public extension HostClient {
    /// Creates or replaces one Kith schedule of an agent (owner only). Exactly one of `cron` and `draft`; a missing `id`
    /// creates. Kith's refusal comes back as `error` with no info, an older host as `ScheduleError(updateHost)`.
    func kithScheduleSave(botId: String, id: String?, task: String, draft: RoutineScheduleDraft, name: String? = nil,
                          timeout: Int? = nil) async throws -> KithScheduleSaved {
        struct Body: Encodable {
            var botId: String
            var id: String?
            var task: String
            var draft: RoutineScheduleDraft
            var name: String?
            var timeout: Int?
        }
        do {
            return try await call("kithScheduleSave", Body(botId: botId, id: id, task: task, draft: draft, name: name, timeout: timeout), timeout: 60)
        } catch { throw KithScheduleEdit.translate(error) }
    }

    /// A job's newest runs, newest first as the log lists them.
    func kithScheduleRuns(botId: String, id: String? = nil, limit: Int? = nil) async throws -> [KithScheduleRun] {
        struct Body: Encodable { var botId: String; var id: String?; var limit: Int? }
        do {
            let answer: KithScheduleRuns = try await call("kithScheduleRuns", Body(botId: botId, id: id, limit: limit), timeout: 30)
            return answer.runs
        } catch { throw KithScheduleEdit.translate(error) }
    }
}
