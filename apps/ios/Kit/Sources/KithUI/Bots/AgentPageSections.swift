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
    let topics: AgentTopics?
    let topicsFailed: Bool
    let topicsEnabled: Bool
    let openUsage: () -> Void
    let openPeople: () -> Void
    let openTopics: () -> Void

    var body: some View {
        GlanceCards {
            GlanceCard(title: "This month", status: spendStatus, action: openUsage) {
                big(usage.map { Spend.money($0.month) } ?? (usageFailed ? "–" : "…"))
            }
            .disabled(!usageEnabled)
            GlanceCard(title: "People", status: peopleStatus, action: openPeople) { faces }
                .disabled(!peopleEnabled)
            GlanceCard(title: "Topics", status: topicsStatus, action: openTopics) {
                big(topics.map { String($0.count) } ?? (topicsFailed ? "–" : "…"))
            }
            .disabled(!topicsEnabled)
        }
    }

    private func big(_ text: String) -> some View {
        Text(text).font(.title.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1).minimumScaleFactor(0.6).frame(height: 40)
    }

    private var spendStatus: String {
        guard let usage else { return usageFailed ? "Unavailable" : "…" }
        return usage.limit.map { "of " + Spend.money($0) } ?? usage.monthLabel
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
        if people.isEmpty { return "Only you" }
        let names = people.prefix(2).map(\.name).joined(separator: ", ")
        return people.count > 2 ? "\(names) +\(people.count - 2)" : names
    }

    private var topicsStatus: String {
        guard let topics else { return topicsFailed ? "Unavailable" : "…" }
        return topics.status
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
                } else if KithFollowUps.plain(info.schedules).isEmpty {
                    PageEmptyLine("No routines yet. Ask it in chat to do something on a schedule.")
                } else {
                    PageGrid {
                        ForEach(KithFollowUps.plain(info.schedules)) { schedule in
                            let line = schedule.rowLine()
                            PageRow(title: schedule.title, subtitle: line.text, shorter: line.shorter, trailing: .chevron,
                                    warning: line.warning, dimmed: line.dimmed, open: open) { RoutineTile(job: schedule) }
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
}

/// What the agent has: its connectors (from `kithTools`, with a status) and its skills, as Extensions rows. A connector row
/// opens Remove; "Add" picks from the installed ones; "See all ›" opens Extensions to install more.
struct AgentExtensionsSection: View {
    let info: KithInfo?
    let tools: AgentToolsStore
    let offline: Bool
    let seeAll: () -> Void
    let add: () -> Void
    let remove: (KithAgentConnector) -> Void
    private let cap = 6

    var body: some View {
        PageSection("Connectors and skills", accessory: { PageSeeAll(action: seeAll) }) {
            let skills = info.map { $0.errors["skills"] == nil ? $0.skills : [] } ?? []
            switch tools.load {
            case .loading:
                PageSkeleton(rows: 2)
            case .tooOld:
                PageEmptyLine("This computer's Kith is too old to add connectors here.")
            case .failed:
                PageEmptyLine("Couldn't read the connectors from Kith.")
            case .loaded:
                if let why = tools.readError { PageEmptyLine("Couldn't read all the connectors: \(why)") }
                if tools.connectors.isEmpty && skills.isEmpty && tools.readError == nil {
                    PageEmptyLine("No connectors or skills yet. Add one here, or install more from Extensions.")
                } else {
                    PageGrid {
                        PageRow(title: "Add a connector", subtitle: "From the ones installed", trailing: .chevron, dimmed: offline, open: offline ? nil : add) {
                            TileIcon(systemName: "plus")
                        }
                        ForEach(tools.connectors.prefix(cap)) { c in
                            let line = (c.isReady ? c.description : c.statusText).oneLineCandidates()
                            PageRow(title: tools.title(of: c), subtitle: line.first ?? "", shorter: Array(line.dropFirst()),
                                    trailing: tools.busy.contains(c.name) ? .busy : c.isReady ? .done(label: "Ready") : .text(c.statusWord),
                                    open: offline ? nil : { remove(c) }) {
                                ServiceLogo(website: nil, name: c.name)
                            }
                        }
                        ForEach(skills.prefix(max(0, cap - tools.connectors.count))) { skill in
                            let line = skill.description.oneLineCandidates()
                            PageRow(title: skill.name, subtitle: line.first ?? "", shorter: Array(line.dropFirst()), trailing: .done(label: "Installed")) { SkillGlyph() }
                        }
                    }
                }
            }
            if let error = tools.changeError {
                PageEmptyLine("Not changed: \(error)")
            }
        }
    }
}

/// The installed connectors this agent doesn't have yet; a tap gives it one.
struct AddConnectorSheet: View {
    let agentName: String
    let tools: AgentToolsStore
    let browse: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Add to \(agentName)") {
                IconButton("Done", systemImage: "checkmark") { dismiss() }
            }
            PageScroll {
                PageSection("Installed") {
                    if tools.addable.isEmpty {
                        PageEmptyLine(tools.available.isEmpty ? "Nothing installed yet." : "\(agentName) has every installed connector.")
                        PageGrid {
                            PageRow(title: "Browse Extensions", subtitle: "Install more", trailing: .chevron, open: { dismiss(); browse() }) {
                                TileIcon(systemName: "puzzlepiece.extension")
                            }
                        }
                    } else {
                        PageGrid {
                            ForEach(tools.addable) { c in
                                PageRow(title: c.title, subtitle: c.auth ?? "",
                                        trailing: tools.busy.contains(c.name) ? .busy : .pill("Add", action: { Task { await tools.connect(c.name, model) } }),
                                        dimmed: model.isOffline) {
                                    ServiceLogo(website: nil, name: c.name)
                                }
                            }
                        }
                    }
                    PageFooter("Only your own chats use it.")
                }
                if let error = tools.changeError {
                    PageErrorLine(error)
                }
            }
        }
        .background(Palette.background)
    }
}

/// The agent's newest topics, read-only: what the Topics card counts. Work has the whole list.
struct AgentTopicsPage: View {
    let name: String
    let topics: AgentTopics?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let topics, !topics.newest.isEmpty {
                ForEach(topics.newest) { topic in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(topic.title.isEmpty ? "Untitled" : topic.title)
                            .font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                        Text(subtitle(topic)).font(.subheadline).foregroundStyle(Palette.muted).lineLimit(1)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                if topics.count > topics.newest.count {
                    PageEmptyLine("The rest are in Work.")
                }
            } else {
                PageEmptyLine("\(name) has no topics yet.")
            }
        }
    }

    private func subtitle(_ topic: WorkTopic) -> String {
        if let ask = topic.ask { return "Waiting on you: \(ask.text)" }
        return topic.lastLine.isEmpty ? "No messages yet" : topic.lastLine
    }
}
