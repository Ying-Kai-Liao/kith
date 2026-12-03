import Foundation
import KithKit

/// The plain-value rules of the blocks contract a renderer must follow, apart from drawing (so they are tested alone).
enum BlockFormat {
    /// A chart's whole number as text, as the contract says: the digits of |y| left-padded to `decimals + 1`, a `.`
    /// before the last `decimals`, `-` in front when y is negative, wrapped in `prefix` and `suffix`.
    static func number(_ y: Int64, decimals: Int64?, prefix: String?, suffix: String?) -> String {
        let places = Int(min(max(decimals ?? 0, 0), 2))
        var digits = String(y.magnitude)
        if digits.count < places + 1 { digits = String(repeating: "0", count: places + 1 - digits.count) + digits }
        if places > 0 { digits.insert(".", at: digits.index(digits.endIndex, offsetBy: -places)) }
        return (prefix ?? "") + (y < 0 ? "-" : "") + digits + (suffix ?? "")
    }

    static func number(_ y: Int64, in chart: Blocks.ChartBlock) -> String {
        number(y, decimals: chart.decimals, prefix: chart.prefix, suffix: chart.suffix)
    }

    /// "14 of 16 merged".
    static func progress(_ block: Blocks.ProgressBlock) -> String {
        let count = "\(block.done) of \(block.total)"
        guard let unit = block.unit, !unit.isEmpty else { return count }
        return count + " " + unit
    }

    /// A video's length: 0:17, 12:03, 1:02:03.
    static func duration(_ seconds: Int64) -> String {
        let s = max(0, seconds)
        let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60)
        return h > 0 ? String(format: "%lld:%02lld:%02lld", h, m, sec) : String(format: "%lld:%02lld", m, sec)
    }

    /// A long text's first lines, and how many lines the fold hides; nil when it does not fold.
    static func fold(_ md: String, at limit: Int) -> (shown: String, hidden: Int)? {
        guard md.count > limit else { return nil }
        let lines = md.components(separatedBy: "\n")
        var shown: [String] = []
        var used = 0
        for line in lines {
            if !shown.isEmpty, used + line.count > limit { break }
            shown.append(line)
            used += line.count
        }
        if shown.count == 1, let only = shown.first, only.count > limit {
            shown = [String(only.prefix(limit)) + "…"]
        }
        return (shown.joined(separator: "\n"), max(1, lines.count - shown.count))
    }

    /// A time of day from epoch milliseconds, in the viewer's zone ("9:41 AM").
    static func clock(ms: Int64) -> String {
        Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .omitted, time: .shortened)
    }

    /// Whether a choice has lapsed: `until` (ms) is past `now`. Never reads the clock.
    static func lapsed(until: Int64?, now: Date) -> Bool {
        guard let until else { return false }
        return until < Int64(now.timeIntervalSince1970 * 1000)
    }
}

/// How a form field's `value` string and the control's own value convert (the Field doc in the contract).
enum FormValue {
    private static func formatter(_ format: String) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.dateFormat = format
        return f
    }

    /// YYYY-MM-DD.
    static func date(_ text: String?) -> Date? { text.flatMap { formatter("yyyy-MM-dd").date(from: $0) } }
    static func text(date: Date) -> String { formatter("yyyy-MM-dd").string(from: date) }
    /// HH:MM, 24 hour.
    static func time(_ text: String?) -> Date? { text.flatMap { formatter("HH:mm").date(from: $0) } }
    static func text(time: Date) -> String { formatter("HH:mm").string(from: time) }

    /// "true" or "false".
    static func toggle(_ text: String?) -> Bool { text == "true" }
    static func text(toggle: Bool) -> String { toggle ? "true" : "false" }

    /// A decimal string: digits, one `.`, an optional leading `-`; anything else a person types is dropped.
    static func number(_ typed: String) -> String {
        var out = ""
        var dot = false
        for ch in typed {
            if ch.isASCII, ch.isNumber { out.append(ch) }
            else if ch == ".", !dot { dot = true; out.append(ch) }
            else if ch == "-", out.isEmpty { out.append(ch) }
            else if ch == ",", !dot { dot = true; out.append(".") }
        }
        return out
    }
}
