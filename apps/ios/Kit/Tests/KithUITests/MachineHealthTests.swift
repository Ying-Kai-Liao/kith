import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func disk(_ mount: String = "/System/Volumes/Data", name: String = "Data", total: Int64 = 500_000_000_000, free: Int64 = 42_000_000_000,
                  kith: [String]? = ["machine"]) -> HostContract.HostDisk {
    HostContract.HostDisk(mount: mount, name: name, totalBytes: total, freeBytes: free, kith: kith)
}

private func health(state: HostContract.HostState? = .ok, holding: Bool? = nil, waiting: Int64 = 0, pressure: HostContract.HostPressure = .normal,
                    disks: [HostContract.HostDisk] = [], cpu: HostContract.JSONValue? = nil) -> HostContract.HostHealth {
    HostContract.HostHealth(
        at: 0, cpu: cpu,
        memory: HostContract.HostMemory(pressure: pressure, usedBytes: 12_000_000_000, totalBytes: 16_000_000_000, swapUsedBytes: 3_000_000_000, swapTotalBytes: 4_000_000_000),
        disks: disks, gate: HostContract.HostGate(running: 3, waiting: waiting, blocked: nil, maxRunning: 4),
        claudeProcesses: 62, state: state, holding: holding)
}

@Test func sizesAreDecimalLikeFinder() {
    #expect(MachineHealth.size(4_000_000_000) == "4 GB")
    #expect(MachineHealth.size(3_540_000_000) == "3.5 GB")
    #expect(MachineHealth.size(42_000_000_000) == "42 GB")
    #expect(MachineHealth.size(500_000_000_000) == "500 GB")
    #expect(MachineHealth.size(1_000_000_000_000) == "1 TB")
    #expect(MachineHealth.size(1_500_000_000_000) == "1.5 TB")
    #expect(MachineHealth.percent(37.6) == "38%")
}

@Test func rowStatusWordsFollowTheSpec() {
    #expect(MachineHealth.rowStatus(nil) == nil)
    #expect(MachineHealth.rowStatus(health(state: nil)) == nil)
    #expect(MachineHealth.rowStatus(health(state: .unknown)) == nil)
    #expect(MachineHealth.rowStatus(health(state: .ok)) == nil)
    #expect(MachineHealth.rowStatus(health(state: .busy)) == .init(text: "Busy", warning: false))
    #expect(MachineHealth.rowStatus(health(state: .busy, holding: true, waiting: 2)) == .init(text: "Busy · 2 waiting", warning: true))
    #expect(MachineHealth.rowStatus(health(state: .lowDisk)) == .init(text: "Low on space", warning: true))
}

@Test func theDataVolumeReadsAsMacintoshHDAndEveryDiskSaysOnlyItsSpace() {
    let rows = MachineHealth.rows(health(disks: [disk(), disk("/Volumes/Work", name: "Work", free: 900_000_000_000, kith: ["agents"]),
                                                  disk("/Volumes/Both", name: "Both", kith: ["machine", "agents"]), disk("/Volumes/X", name: "X", kith: nil)]))
    let disks = rows.filter { $0.title != "Agents" && $0.title != "Memory" }
    #expect(disks.map(\.title) == ["Macintosh HD", "Work", "Both"])
    #expect(disks[0].value == "42 GB free of 500 GB")
    #expect(disks[1].value.hasSuffix(" GB") && !disks[1].value.contains("·"))
    #expect(disks[2].value.hasSuffix(" GB") && !disks[2].value.contains("·"))
}

@Test func agentsMemoryAndCpuRows() {
    let cpu: HostContract.JSONValue = .object(["percent": .double(38.2), "cores": .int(10), "load1": .double(104.4)])
    let calm = MachineHealth.rows(health(pressure: .normal, cpu: cpu))
    #expect(calm.map(\.title) == ["Agents", "CPU", "Memory"])
    #expect(calm[0].value == "3 running of 4")
    #expect(calm[1].value == "38%")
    #expect(calm[2].value == "Normal · 12 of 16 GB used")
    let strained = MachineHealth.rows(health(state: .busy, holding: true, waiting: 2, pressure: .warn, cpu: cpu))
    #expect(strained.map(\.title) == ["Agents", "CPU", "Load", "Claude processes", "Memory"])
    #expect(strained[0].value == "3 running of 4 · 2 waiting")
    #expect(strained[2].value == "104 on 10 cores")
    #expect(strained[3].value == "62")
    #expect(strained[4].value == "Tight · 12 of 16 GB used · 3 GB swap")
    #expect(strained[1].meter?.strained == true)
}

@Test func anOlderHostIsUnknownAndUpdatedCountsSeconds() {
    #expect(MachineHealth.isUnknown(health(state: nil)))
    #expect(!MachineHealth.isUnknown(health(state: .ok)))
    #expect(MachineHealth.updated(2) == "Updated just now")
    #expect(MachineHealth.updated(12) == "Updated 12 s ago")
}

@Test func nowRowsSplitTheValueFromTheFigures() {
    let cpu: HostContract.JSONValue = .object(["percent": .double(98), "cores": .int(10), "load1": .double(104)])
    let busy = MachineHealth.nowRows(health(state: .busy, holding: true, waiting: 3, pressure: .warn,
                                           disks: [disk(kith: ["machine", "agents"])], cpu: cpu))
    #expect(busy.map(\.title) == ["Agents", "CPU", "Claude processes", "Memory", "Macintosh HD"])
    #expect(busy[0].value == "3 running of 4 · 3 waiting")
    #expect(busy[1].detail == "Load 104 on 10 cores" && busy[1].strained)
    #expect(busy[2].value == "62" && busy[2].fraction == nil)
    #expect(busy[3].value == "Tight" && busy[3].detail == "12 of 16 GB · swap 3 GB" && busy[3].strained)
    #expect(busy[4].value == "42 GB free" && busy[4].detail == "of 500 GB")

    let calm = MachineHealth.nowRows(health(state: .ok, disks: [disk(kith: ["machine"])], cpu: cpu))
    #expect(!calm.map(\.title).contains("Claude processes"))
    #expect(calm.first { $0.title == "CPU" }?.detail == nil)
    #expect(calm.first { $0.title == "Memory" }?.detail == "12 of 16 GB")
}

@Test func theSectionsAgoWords() {
    #expect(MachineHealth.ago(2) == "Just now")
    #expect(MachineHealth.ago(12) == "12 s ago")
    #expect(MachineHealth.ago(130) == "2 min ago")
}
