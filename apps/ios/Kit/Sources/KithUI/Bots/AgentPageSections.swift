import KithKit
import SwiftUI

/// The agent page's blocks in the Extensions look (DESIGN.md "Page style"): the glance cards, Routines and
/// Connectors & skills. Plain inputs, no store: the page passes what it has and the closures it opens things with.
struct AgentGlance: View {
    let usage: AgentUsage?
    let usageFailed: Bool
    let usageEnabled: Bool
    let people: [AccessTab.Person]?
    let peopleEnabled: Bool
    let info: KithInfo?
    let openUsage: () -> Void
    let openPeople: () -> Void
    let openMemory: () -> Void

    var body: some View {
        GlanceCards {
            GlanceCard(title: "This month", status: spendStatus, action: openUsage) {
                big(usage.map { Spend.money($0.month) } ?? (usageFailed ? "–" : "…"))
            }
            .disabled(!usageEnabled)
            GlanceCard(title: "People", status: peopleStatus, action: openPeople) { faces }
                .disabled(!peopleEnabled)
            // Topics per agent aren't on the page's data yet (they live in Work); Memory stands in.
            GlanceCard(title: "Memory", status: memoryStatus, action: openMemory) {
                Image(systemName: "brain").font(.title2).foregroundStyle(Palette.text).frame(height: 40)
            }
        }
    }

    private func big(_ text: String) -> some View {
        Text(text).font(.title.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1).minimumScaleFactor(0.6).frame(height: 40)
    }

    private var spendStatus: String {
        guard let usage else { return usageFailed ? "Unavailable" : "…" }
        return usage.monthLabel
    }

    @ViewBuilder private var faces: some View {
        if let people, !people.isEmpty {
            HStack(spacing: -8) {
                ForEach(people.prefix(3)) { person in
                    PersonFace(name: person.name, id: person.id, size: 32)
                        .padding(2)
                        .background(Circle().fill(Palette.background))
                }
            }
            .frame(height: 40)
        } else if people == nil {
            big("…")
        } else {
            Image(systemName: "person").font(.title2).foregroundStyle(Palette.text).frame(height: 40)
        }
    }

    private var peopleStatus: String {
        guard let people else { return "…" }
        return people.isEmpty ? "Only you" : people.count == 1 ? "1 person" : "\(people.count) people"
    }

    private var memoryStatus: String {
        guard let count = info?.memory?.files.count, count > 0 else { return "What it knows" }
        return count == 1 ? "1 note" : "\(count) notes"
    }
}

/// One row per kith schedule; the rows and "See all ›" open the Routines page, where pause, resume and run live.
struct AgentRoutinesSection: View {
    let kith: KithInfoStore?
    let open: () -> Void

    var body: some View {
        PageSection("Routines", accessory: { PageSeeAll(action: open) }) {
            if let info = kith?.info {
                if info.errors["schedules"] != nil {
                    PageEmptyLine("Couldn't read the routines from Kith.")
                } else if info.schedules.isEmpty {
                    PageEmptyLine("No routines yet. Ask it in chat to do something on a schedule.")
                } else {
                    PageGrid {
                        ForEach(info.schedules) { schedule in
                            PageRow(title: schedule.task.isEmpty ? schedule.id : schedule.task, subtitle: subtitle(schedule),
                                    trailing: .text(Self.statusWord(schedule)), open: open) { TileIcon(systemName: "clock") }
                        }
                    }
                }
            } else if kith?.isLoading ?? false {
                PageSkeleton(rows: 2)
            } else {
                PageEmptyLine("Routines show here once Kith answers.")
            }
        }
    }

    static func statusWord(_ schedule: KithSchedule) -> String {
        if schedule.isRunning { return "Running" }
        if schedule.paused { return "Paused" }
        return schedule.lastRun == nil ? "Never run" : "Done"
    }

    private func subtitle(_ schedule: KithSchedule) -> String {
        guard let last = schedule.lastRun else { return schedule.plainCron }
        return schedule.plainCron + " · " + kithAgo(last.date)
    }
}

/// What the agent has: its MCP servers and skills as Extensions rows with the done mark. Kith keeps these, so
/// there is no Add here; "See all ›" opens Extensions, and Advanced asks builder for a change.
struct AgentExtensionsSection: View {
    let info: KithInfo?
    let seeAll: () -> Void
    private let cap = 6

    var body: some View {
        PageSection("Connectors & skills", accessory: { PageSeeAll(action: seeAll) }) {
            if let info {
                let servers = info.errors["mcp_servers"] == nil ? info.mcpServers : []
                let skills = info.errors["skills"] == nil ? info.skills : []
                if servers.isEmpty && skills.isEmpty {
                    PageEmptyLine(info.errors["mcp_servers"] != nil || info.errors["skills"] != nil
                        ? "Couldn't read the connectors and skills from Kith." : "No connectors or skills yet.")
                } else {
                    PageGrid {
                        ForEach(servers.prefix(cap)) { server in
                            PageRow(title: server.name, subtitle: Self.detail(server), trailing: .done(label: "Installed")) {
                                ServiceLogo(website: nil, name: server.name)
                            }
                        }
                        ForEach(skills.prefix(max(0, cap - servers.count))) { skill in
                            PageRow(title: skill.name, subtitle: skill.description, trailing: .done(label: "Installed")) { SkillGlyph() }
                        }
                    }
                }
            } else {
                PageSkeleton(rows: 2)
            }
        }
    }

    private static func detail(_ server: KithMCPServer) -> String {
        if let host = server.url.flatMap({ URL(string: $0)?.host() }) { return host }
        return server.kind ?? server.command ?? "Connector"
    }
}
