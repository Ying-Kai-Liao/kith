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
                            PageRow(title: schedule.title, subtitle: subtitle(schedule), shorter: shorter(schedule),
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

    /// The schedule with when it last ran; the row falls back to the schedule alone when that does not fit, never "…".
    private func subtitle(_ schedule: KithSchedule) -> String {
        guard let last = schedule.lastRun else { return schedule.plainCron }
        return schedule.plainCron + " · " + kithAgo(last.date)
    }

    private func shorter(_ schedule: KithSchedule) -> [String] {
        schedule.lastRun == nil ? [] : [schedule.plainCron]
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
        PageSection("Connectors & skills", accessory: {
            HStack(spacing: 14) {
                if case .loaded = tools.load { Button("Add", action: add).font(.subheadline.weight(.semibold)).disabled(offline) }
                PageSeeAll(action: seeAll)
            }
        }) {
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
            CardForm {
                CardSection("Installed", footer: "Only your own chats use it.") {
                    if tools.addable.isEmpty {
                        SheetNote(text: tools.available.isEmpty ? "Nothing installed yet." : "\(agentName) has every installed connector.")
                        Button("Browse Extensions") { dismiss(); browse() }.buttonStyle(.secondary)
                    }
                    ForEach(tools.addable) { c in
                        Button { Task { await tools.connect(c.name, model) } } label: {
                            SheetRow(icon: "plus.circle", title: c.title, detail: c.auth, accent: true) {
                                if tools.busy.contains(c.name) { Spinner() }
                            }
                        }
                        .buttonStyle(.plain)
                        .disabled(model.isOffline || tools.busy.contains(c.name))
                    }
                }
                if let error = tools.changeError {
                    CardSection { Text(error).foregroundStyle(Palette.danger) }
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
