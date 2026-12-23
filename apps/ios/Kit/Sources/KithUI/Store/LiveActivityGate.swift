/// Whether this phone keeps a Live Activity for a chat on a computer. The host refuses `registerActivity` and
/// `unregisterActivity` to an invited person on purpose, so theirs would freeze on "working": none is started for them.
public enum LiveActivityGate {
    public static func follows(isOwner: Bool) -> Bool { isOwner }
}
