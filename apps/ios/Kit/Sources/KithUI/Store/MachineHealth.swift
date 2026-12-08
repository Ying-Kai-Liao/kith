import Foundation
import KithKit

/// What a Mac's `hostHealth` says, turned into the words and numbers the screens show. The host judges the
/// thresholds (state, holding, blocked); nothing here re-judges them. Pure, so it is unit-tested.
public enum MachineHealth {
    public typealias Health = HostContract.HostHealth

    /// The Data volume is what Finder calls Macintosh HD.
    static let dataMount = "/System/Volumes/Data"

    // MARK: units

    /// Decimal GB like Finder: no decimals from 10 GB, one below (a whole ".0" is dropped); TB from 1,000 GB.
    public static func size(_ bytes: Int64) -> String {
        let gb = Double(max(bytes, 0)) / 1_000_000_000
        return gb >= 1000 ? "\(number(gb / 1000)) TB" : "\(number(gb)) GB"
    }

    /// The number alone, for "12 of 16 GB used".
    public static func gbNumber(_ bytes: Int64) -> String { number(Double(max(bytes, 0)) / 1_000_000_000) }

    private static func number(_ v: Double) -> String {
        if v >= 10 { return String(Int(v.rounded())) }
        let tenth = (v * 10).rounded() / 10
        return tenth == tenth.rounded() ? String(Int(tenth)) : String(format: "%.1f", tenth)
    }

    public static func percent(_ p: Double) -> String { "\(Int(p.rounded()))%" }

    // MARK: cpu

    public struct Cpu: Equatable {
        public var percent: Double
        public var cores: Int
        public var load1: Double?
    }

    /// The host sends cpu as json; nil where it was not read.
    public static func cpu(_ health: Health) -> Cpu? {
        guard case let .object(o)? = health.cpu, let p = o["percent"]?.number else { return nil }
        return Cpu(percent: p, cores: Int(o["cores"]?.number ?? 0), load1: o["load1"]?.number)
    }

    // MARK: row status

    /// What the computer row adds after "Online · 6 agents". Nothing for ok and for a host that predates `state`.
    public struct RowStatus: Equatable {
        public var text: String
        /// Amber: a held run or low space. Plain "Busy" stays grey.
        public var warning: Bool
    }

    public static func rowStatus(_ health: Health?) -> RowStatus? {
        guard let health, let state = health.state else { return nil }
        switch state {
        case .ok, .unknown: return nil
        case .lowDisk: return RowStatus(text: "Low on space", warning: true)
        case .busy:
            let waiting = health.gate?.waiting ?? 0
            if health.holding == true { return RowStatus(text: "Busy · \(waiting) waiting", warning: true) }
            return RowStatus(text: "Busy", warning: false)
        }
    }

    /// An older host has no `state`: the page says so in one muted line.
    public static func isUnknown(_ health: Health) -> Bool {
        health.state == nil || health.state == .unknown
    }

    // MARK: problems

    /// Held runs first, then low space; both can hold at once.
    static func problemKinds(_ health: Health?) -> [ComputerProblem.Kind] {
        guard let health, let state = health.state else { return [] }
        var kinds: [ComputerProblem.Kind] = []
        if health.holding == true, let gate = health.gate {
            let waiting = Int(gate.waiting)
            if gate.blocked == .memory {
                kinds.append(.shortOnMemory(waiting: waiting))
            } else if gate.blocked == .slots, state == .busy {
                kinds.append(.overloaded(processes: health.claudeProcesses.map(Int.init), waiting: waiting))
            }
        }
        if state == .lowDisk, let disk = lowestKithDisk(health) {
            kinds.append(.lowSpace(disk: diskName(disk), freeBytes: disk.freeBytes, holdsAgents: disk.kith?.contains("agents") == true))
        }
        return kinds
    }

    static func lowestKithDisk(_ health: Health) -> HostContract.HostDisk? {
        health.disks.filter { !($0.kith ?? []).isEmpty }.min { $0.freeBytes < $1.freeBytes }
    }

    public static func diskName(_ disk: HostContract.HostDisk) -> String { disk.mount == dataMount ? "Macintosh HD" : disk.name }

    public static func plural(_ n: Int, _ one: String, _ many: String) -> String { n == 1 ? one : many }

    // MARK: the page's "Right now"

    public struct Meter: Equatable {
        public var fraction: Double
        public var strained: Bool
    }

    public struct Row: Equatable {
        public var title: String
        public var value: String
        public var meter: Meter?
    }

    /// The rows under "Right now", in the order the page shows them (the problem card comes before them).
    public static func rows(_ health: Health) -> [Row] {
        let busy = health.state == .busy
        var rows: [Row] = []
        if let gate = health.gate {
            var line = "\(gate.running) running of \(gate.maxRunning)"
            if gate.waiting > 0 { line += " · \(gate.waiting) waiting" }
            rows.append(Row(title: "Agents", value: line, meter: nil))
        }
        if let cpu = cpu(health) {
            rows.append(Row(title: "CPU", value: percent(cpu.percent), meter: Meter(fraction: cpu.percent / 100, strained: busy)))
            if busy {
                if let load = cpu.load1, cpu.cores > 0 {
                    rows.append(Row(title: "Load", value: "\(Int(load.rounded())) on \(cpu.cores) cores", meter: nil))
                }
                if let n = health.claudeProcesses { rows.append(Row(title: "Claude processes", value: String(n), meter: nil)) }
            }
        }
        if let memory = memoryRow(health) { rows.append(memory) }
        let lowest = lowestKithDisk(health)
        for disk in health.disks where !(disk.kith ?? []).isEmpty {
            rows.append(diskRow(disk, lowest: lowest, state: health.state))
        }
        return rows
    }

    static func memoryRow(_ health: Health) -> Row? {
        let m = health.memory
        guard let pressure = m.pressure else { return nil }
        let word = switch pressure { case .normal: "Normal"; case .warn: "Tight"; case .critical: "Critical" }
        var line = word
        var meter: Meter?
        if let used = m.usedBytes, let total = m.totalBytes, total > 0 {
            line += " · \(gbNumber(used)) of \(size(total)) used"
            meter = Meter(fraction: Double(used) / Double(total), strained: pressure != .normal)
        }
        if pressure != .normal, let swap = m.swapUsedBytes { line += " · \(size(swap)) swap" }
        return Row(title: "Memory", value: line, meter: meter)
    }

    static func diskRow(_ disk: HostContract.HostDisk, lowest: HostContract.HostDisk?, state: HostContract.HostState?) -> Row {
        let tags = Set(disk.kith ?? [])
        let note = tags.count > 1 ? "Kith and your agents' work live here" : tags.contains("machine") ? "Kith runs here" : "your agents' work"
        let used = disk.totalBytes > 0 ? 1 - Double(disk.freeBytes) / Double(disk.totalBytes) : 0
        let strained = state == .lowDisk && disk.mount == lowest?.mount
        return Row(title: diskName(disk), value: "\(size(disk.freeBytes)) free of \(size(disk.totalBytes)) · \(note)",
                   meter: Meter(fraction: used, strained: strained))
    }

    // MARK: the page's "Right now" as page-kit rows

    /// One row of the Mac page's "Right now" section: a meter row when `fraction` is set, a plain row otherwise.
    public struct NowRow: Equatable {
        public var title: String
        public var value: String
        public var detail: String?
        public var fraction: Double?
        public var strained: Bool
        public var icon: String
    }

    /// The same numbers as `rows`, split the way board v5 draws them: a short value on the right and the figures under the bar.
    public static func nowRows(_ health: Health) -> [NowRow] {
        let busy = health.state == .busy
        var rows: [NowRow] = []
        if let gate = health.gate {
            var line = "\(gate.running) running of \(gate.maxRunning)"
            if gate.waiting > 0 { line += " · \(gate.waiting) waiting" }
            rows.append(NowRow(title: "Agents", value: line, detail: nil, fraction: nil, strained: gate.waiting > 0, icon: "person.2"))
        }
        if let cpu = cpu(health) {
            var detail: String?
            if busy, let load = cpu.load1, cpu.cores > 0 { detail = "Load \(Int(load.rounded())) on \(cpu.cores) cores" }
            rows.append(NowRow(title: "CPU", value: percent(cpu.percent), detail: detail, fraction: cpu.percent / 100, strained: busy, icon: "cpu"))
            if busy, let n = health.claudeProcesses {
                rows.append(NowRow(title: "Claude processes", value: String(n), detail: nil, fraction: nil, strained: false, icon: "bolt"))
            }
        }
        let m = health.memory
        if let pressure = m.pressure {
            let word = switch pressure { case .normal: "Normal"; case .warn: "Tight"; case .critical: "Critical" }
            var detail: String?
            var fraction = 0.0
            if let used = m.usedBytes, let total = m.totalBytes, total > 0 {
                detail = "\(gbNumber(used)) of \(size(total))"
                fraction = Double(used) / Double(total)
            }
            if pressure != .normal, let swap = m.swapUsedBytes { detail = [detail, "swap \(size(swap))"].compactMap { $0 }.joined(separator: " · ") }
            rows.append(NowRow(title: "Memory", value: word, detail: detail, fraction: fraction, strained: pressure != .normal, icon: "memorychip"))
        }
        let lowest = lowestKithDisk(health)
        for disk in health.disks where !(disk.kith ?? []).isEmpty {
            let used = disk.totalBytes > 0 ? 1 - Double(disk.freeBytes) / Double(disk.totalBytes) : 0
            rows.append(NowRow(title: diskName(disk), value: "\(size(disk.freeBytes)) free", detail: "of \(size(disk.totalBytes))", fraction: used,
                               strained: health.state == .lowDisk && disk.mount == lowest?.mount, icon: "internaldrive"))
        }
        return rows
    }

    /// The section's "Just now" / "12 s ago" / "2 min ago", from how long ago the numbers were read.
    public static func ago(_ seconds: Int) -> String {
        if seconds < 5 { return "Just now" }
        return seconds < 60 ? "\(seconds) s ago" : "\(seconds / 60) min ago"
    }

    /// "Updated just now" under 5 s, else "Updated 12 s ago" (minutes from a minute).
    public static func updated(_ seconds: Int) -> String {
        if seconds < 5 { return "Updated just now" }
        return seconds < 60 ? "Updated \(seconds) s ago" : "Updated \(seconds / 60) min ago"
    }
}

private extension HostContract.JSONValue {
    var number: Double? {
        switch self {
        case let .int(v): Double(v)
        case let .double(v): v
        default: nil
        }
    }
}
