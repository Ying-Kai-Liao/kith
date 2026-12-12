import Network
import Testing
@testable import KithKit

/// When a new network path restarts the channel: only a different set of network kinds does. A restart fails every
/// call in flight, so a VPN or AWDL interface coming and going must not cause one.
struct ChannelTransportNetworkTests {
    private func restarts(_ from: [NWInterface.InterfaceType]?, _ to: [NWInterface.InterfaceType]) -> Bool {
        ChannelTransport.shouldRestart(last: from.map(ChannelTransport.networkKinds), now: ChannelTransport.networkKinds(to))
    }

    @Test func wifiToCellularAndBackRestarts() {
        #expect(restarts([.wifi], [.cellular]))
        #expect(restarts([.cellular], [.wifi]))
    }

    @Test func losingOneOfTwoKindsRestarts() {
        #expect(restarts([.wifi, .cellular], [.cellular]))
    }

    @Test func aVpnAwdlOrLoopbackComingGoingOrReorderedDoesNot() {
        #expect(!restarts([.cellular], [.cellular, .other]))
        #expect(!restarts([.cellular, .other], [.cellular]))
        #expect(!restarts([.cellular], [.loopback, .cellular, .other, .other]))
        #expect(!restarts([.wifi, .cellular], [.cellular, .wifi]))
    }

    @Test func theFirstReportIsNoChange() {
        #expect(!restarts(nil, [.cellular]))
    }
}
