import Foundation
import KithKit

extension BotStore {
    /// Reads how the computer is doing. Only an owned, online computer is asked; a failed call keeps the last answer
    /// (an offline or unreachable computer's connection wins on screen, so old numbers never show as live).
    public func refreshMachineHealth() async {
        guard connection == .online, isOwner, let client else { return }
        guard let health: HostContract.HostHealth = try? await client.call(.hostHealth, HostContract.HostHealthParams()) else { return }
        machineHealth = health
        machineHealthAt = Date()
    }
}

extension AccountStore {
    /// One pass over the owned computers that are online: the row status and the problem cards.
    public func refreshMachineHealth() async {
        for computer in ownedComputers { await store(for: computer.id)?.refreshMachineHealth() }
    }
}
