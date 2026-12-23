import ActivityKit
import KithKit
import KithUI
import Foundation
import UIKit
import UserNotifications
import os

private let log = Logger(subsystem: "com.yingkailiao.kith.ios", category: "Push")

private var apnsEnvironment: String {
    Bundle.main.object(forInfoDictionaryKey: "KithAPNSEnvironment") as? String ?? "production"
}

/// Turns an APNs token into a relay ticket (see serve/relay/src/index.ts). The ticket works only for pushes
/// signed by `computerId`, and expires; this phone mints a fresh one each time it registers with the computer.
private func relayTicket(token: Data, kind: String, computerId: ComputerID) async throws -> String {
    struct Body: Encodable { var token: String; var env: String; var kind: String; var bundleId: String; var computerId: String }
    struct Res: Decodable { var ticket: String }
    var req = URLRequest(url: URL(string: "\(SharedStore.relayURL)/register")!)
    req.httpMethod = "POST"
    req.setValue("application/json", forHTTPHeaderField: "Content-Type")
    req.httpBody = try JSONEncoder().encode(Body(token: token.map { String(format: "%02x", $0) }.joined(), env: apnsEnvironment, kind: kind, bundleId: Bundle.main.bundleIdentifier ?? "com.yingkailiao.kith.ios", computerId: computerId))
    req.timeoutInterval = 15
    let (data, response) = try await URLSession.shared.data(for: req)
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
        throw URLError(.badServerResponse)
    }
    let ticket = try JSONDecoder().decode(Res.self, from: data).ticket
    guard !ticket.isEmpty else { throw URLError(.cannotParseResponse) }
    return ticket
}

/// The relay audience of tickets the cloud pushes person-chat messages with (serve/relay `CLOUD_AUDIENCE`).
private let cloudAudience: ComputerID = "kith-cloud"

/// Registers this phone for input, completion, and failure alerts with every computer it's connected to.
/// Each ticket carries this context's push key so the computer can seal the alert text (spec §6.7).
@MainActor
final class PushRegistrar {
    static let shared = PushRegistrar()

    private var deviceToken: Data?
    /// PushKit's token for ringing calls; nil until iOS hands it out.
    private var voipToken: Data?
    private var stores: [ComputerID: WeakStore] = [:]
    private var registrations: [ComputerID: Task<Void, Never>] = [:]

    private struct WeakStore { weak var store: BotStore? }

    /// The signed-in account's cloud, once this phone is registered with it: where the person-chat ticket goes.
    private var cloud: CloudClient?
    private var cloudTicket: Task<Void, Never>?

    #if DEBUG
    /// Device acceptance checks can inspect only the explicitly selected test bot's notifications.
    /// No keys, tickets, account identifiers, or unrelated notification content are logged.
    func verifyDeliveryIfRequested() {
        guard let botId = ProcessInfo.processInfo.environment["KITH_PUSH_VERIFY_BOT"] else { return }
        let activities = Activity<BotActivityAttributes>.activities.filter { $0.attributes.botId == botId }.map {
            ["status": $0.content.state.status, "state": String(describing: $0.activityState)]
        }
        Task {
            let center = UNUserNotificationCenter.current()
            let settings = await center.notificationSettings()
            let delivered = await center.deliveredNotifications().filter {
                $0.request.content.userInfo["botId"] as? String == botId
            }
            let notifications = delivered.map {
                ["title": $0.request.content.title, "subtitle": $0.request.content.subtitle,
                 "body": $0.request.content.body, "category": $0.request.content.categoryIdentifier]
            }
            if ProcessInfo.processInfo.environment["KITH_PUSH_CLEAR_TEST_NOTIFICATIONS"] == "1" {
                center.removeDeliveredNotifications(withIdentifiers: delivered.map { $0.request.identifier })
            }
            let result: [String: Any] = [
                "notifications": notifications, "activities": activities,
                "authorization": settings.authorizationStatus.rawValue,
                "alerts": settings.alertSetting.rawValue,
                "notificationCenter": settings.notificationCenterSetting.rawValue,
            ]
            if let data = try? JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]),
               let text = String(data: data, encoding: .utf8) {
                print("KITH_PUSH_VERIFICATION \(text)")
            }
        }
    }
    #endif

    func deactivate() {
        cloudTicket?.cancel()
        cloudTicket = nil
        cloud = nil
        registrations.values.forEach { $0.cancel() }
        registrations = [:]
        stores = [:]
    }

    /// nil until asked; false once turned off in the Settings app.
    func isAllowed() async -> Bool? {
        switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .authorized, .provisional, .ephemeral: true
        case .denied: false
        default: nil
        }
    }

    func requestAuthorization() async -> Bool {
        let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        if granted { UIApplication.shared.registerForRemoteNotifications() }
        return granted
    }

    func didRegister(token: Data) {
        deviceToken = token
        resync()
    }

    func didRegister(voipToken token: Data?) {
        voipToken = token
        resync()
    }

    /// The in-app switch; off asks every computer to stop alerting this phone.
    static var enabled: Bool { UserDefaults.standard.object(forKey: "notificationsEnabled") as? Bool ?? true }

    func resync() {
        for entry in stores.values { if let store = entry.store { syncDevice(with: store) } }
        syncCloudTicket()
    }

    /// Called once the cloud knows this device (a ticket for an unknown one is refused).
    func syncCloud(_ cloud: CloudClient) {
        self.cloud = cloud
        syncCloudTicket()
    }

    /// Gives the cloud a relay ticket for this phone, so a new person-chat message can reach it as a push (the
    /// cloud pushes through the relay with its own key; it never sees the APNs token). Off in the app's switch: none.
    private func syncCloudTicket() {
        guard let cloud else { return }
        cloudTicket?.cancel()
        guard Self.enabled else {
            cloudTicket = Task { _ = try? await cloud.putPushTicket(nil) }
            return
        }
        guard let token = deviceToken else { return }
        cloudTicket = Task {
            do {
                let ticket = try await relayTicket(token: token, kind: "alert", computerId: cloudAudience)
                try Task.checkCancellation()
                try await cloud.putPushTicket(ticket)
            } catch is CancellationError {
                return
            } catch {
                log.error("person chat push registration failed: \(error.localizedDescription)")
            }
        }
    }

    /// Sends our ticket to a computer whenever we have both a token and a connection to it.
    func syncDevice(with store: BotStore) {
        let id = store.computer.id
        stores[id] = WeakStore(store: store)
        LiveActivities.shared.resume(with: store)
        guard Self.enabled else {
            registrations[id]?.cancel()
            registrations[id] = Task { [weak store] in
                do { try await store?.client?.unregisterDevice() } catch {
                    log.error("device unregistration failed: \(error.localizedDescription)")
                }
            }
            return
        }
        guard let token = deviceToken else {
            Task {
                let settings = await UNUserNotificationCenter.current().notificationSettings()
                if settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional { UIApplication.shared.registerForRemoteNotifications() }
            }
            return
        }
        registrations[id]?.cancel()
        let storage = store.storage
        let voipToken = voipToken
        registrations[id] = Task { [weak store] in
            do {
                let identity = try DeviceIdentity.load(context: storage)
                let ticket = try await relayTicket(token: token, kind: "alert", computerId: id)
                // A relay that predates voip tickets refuses one: alerts must still register.
                let voipTicket: String? = if let voipToken { try? await relayTicket(token: voipToken, kind: "voip", computerId: id) } else { nil }
                try Task.checkCancellation()
                guard let client = store?.client else { return }
                try await client.registerDevice(ticket: ticket, voipTicket: voipTicket, relay: SharedStore.relayURL, name: UIDevice.current.name,
                                                pushKey: identity.pushKey, ctx: storage.id,
                                                labels: store?.computer.labelFamily ?? .kith)
                log.info("device registered with a computer")
            } catch is CancellationError {
                return
            } catch {
                log.error("device registration failed: \(error.localizedDescription)")
            }
        }
    }
}

/// One Live Activity per bot the user delegated to from this phone.
@MainActor
final class LiveActivities {
    static let shared = LiveActivities()

    private var requests: [String: Task<Void, Never>] = [:]
    /// The client each computer's activities were registered through, so ending one can unregister it.
    private var clients: [ComputerID: HostClient] = [:]

    #if DEBUG
    /// Simulator-only visual verification. No host, relay, or APNs request.
    func previewIfRequested() async {
        #if targetEnvironment(simulator)
        guard let status = ProcessInfo.processInfo.environment["KITH_ACTIVITY_PREVIEW"] else { return }
        for activity in Activity<BotActivityAttributes>.activities where activity.attributes.botId.hasPrefix("kith-design-preview-") {
            await activity.end(nil, dismissalPolicy: .immediate)
        }
        guard status != "stop", var bot = Bot.widgetPreview.first else { return }
        try? await Task.sleep(for: .milliseconds(500))
        for index in 0..<(status == "multiple" ? 2 : 1) {
            bot.id = "kith-design-preview-\(index)"
            bot.name = index == 0 ? "Reviewer" : "Builder"
            let state = BotActivityAttributes.ContentState(
                status: status == "multiple" ? (index == 0 ? "needsInput" : "working") : status == "stale" ? "working" : status,
                activity: status == "needsInput" || status == "multiple" ? "Review the proposed changes." : "Running the test suite.",
                startedAt: .now - 154)
            do {
                _ = try Activity.request(attributes: BotActivityAttributes(bot: bot, computerId: "preview", link: AppEnvironment.current.link("computers")),
                    content: .init(state: state, staleDate: status == "stale" ? .now - 1 : .now + 900), pushType: nil)
            } catch { log.error("Simulator activity preview: \(error.localizedDescription)") }
        }
        #endif
    }
    #endif

    func endAll() {
        requests.values.forEach { $0.cancel() }
        requests.removeAll()
        let ids = Set(Activity<BotActivityAttributes>.activities.map(\.id))
        let clients = self.clients
        self.clients.removeAll()
        Task.detached {
            for activity in Activity<BotActivityAttributes>.activities where ids.contains(activity.id) {
                await activity.end(nil, dismissalPolicy: .immediate)
                await Self.unregister(activity.attributes, client: clients[activity.attributes.computerId])
            }
        }
    }

    private nonisolated static func find(_ ref: BotReference) -> Activity<BotActivityAttributes>? {
        Activity<BotActivityAttributes>.activities.first { $0.attributes.botId == ref.botId && $0.attributes.computerId == ref.computerId }
    }

    /// Follows a message from this phone: the activity starts as it leaves (Sending), waits with
    /// it in the relay mailbox while the computer is offline, then follows the bot's own status.
    func sent(_ ref: BotReference, bot: Bot, progress: SendProgress, store: BotStore) {
        let status: String
        switch progress {
        case .sending: status = "sending"
        case .queued: status = "queued"
        case .delivered: status = bot.needsInput ? "needsInput" : "working"
        case .failed:
            let state = BotActivityAttributes.ContentState(status: "error", activity: "Couldn't send", startedAt: nil)
            let client = clients[ref.computerId]
            Task.detached { await Self.apply(ref, state: state, end: true, client: client) }
            return
        case .cancelled:
            let client = clients[ref.computerId]
            Task.detached {
                guard let activity = Self.find(ref) else { return }
                await activity.end(nil, dismissalPolicy: .immediate)
                await Self.unregister(activity.attributes, client: client)
            }
            return
        }
        // After the switch: a failed or cancelled send still ends one an older version started.
        guard LiveActivityGate.follows(isOwner: store.isOwner) else { return }
        let state = BotActivityAttributes.ContentState(status: status, activity: "", startedAt: progress == .delivered ? .now : nil)
        // A mailbox message may wait hours for its computer: that isn't a delayed update.
        let staleDate: Date? = progress == .queued ? nil : .now + 15 * 60
        if Self.find(ref) != nil {
            Task.detached { await Self.find(ref)?.update(.init(state: state, staleDate: staleDate)) }
            return
        }
        guard UserDefaults.standard.object(forKey: "liveActivitiesEnabled") as? Bool ?? true,
              ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        let attributes = BotActivityAttributes(bot: bot, computerId: ref.computerId, link: store.storage.botURL(ref))
        if let client = store.client { clients[ref.computerId] = client }
        do {
            let activity = try Activity.request(attributes: attributes, content: .init(state: state, staleDate: staleDate), pushType: .token)
            // Offline (mailbox): `resume(with:)` registers the push token once the computer connects.
            if let client = store.client { observe(activity, client: client) }
        } catch {
            log.error("Live activity not started: \(error.localizedDescription)")
        }
    }

    /// Reattach token observers after a relaunch or connection replacement.
    func resume(with store: BotStore) {
        guard LiveActivityGate.follows(isOwner: store.isOwner) else {
            // Left over from a version that started them for a guest: nothing would ever finish it.
            let computerId = store.computer.id
            for activity in Activity<BotActivityAttributes>.activities where activity.attributes.computerId == computerId {
                requests.removeValue(forKey: activity.id)?.cancel()
            }
            clients[computerId] = nil
            Task.detached {
                for activity in Activity<BotActivityAttributes>.activities where activity.attributes.computerId == computerId {
                    await activity.end(nil, dismissalPolicy: .immediate)
                }
            }
            return
        }
        guard UserDefaults.standard.object(forKey: "liveActivitiesEnabled") as? Bool ?? true else { return }
        guard let client = store.client else { return }
        for activity in Activity<BotActivityAttributes>.activities
            where activity.attributes.computerId == store.computer.id {
            observe(activity, client: client)
        }
        clients[store.computer.id] = client
    }

    private func observe(_ activity: Activity<BotActivityAttributes>, client: HostClient) {
        requests[activity.id]?.cancel()
        requests[activity.id] = Task {
            if let token = activity.pushToken { await Self.register(token, activity: activity, client: client) }
            for await token in activity.pushTokenUpdates {
                guard !Task.isCancelled else { return }
                await Self.register(token, activity: activity, client: client)
            }
        }
    }

    private static func register(_ token: Data, activity: Activity<BotActivityAttributes>, client: HostClient) async {
        for attempt in 0..<3 {
            do {
                try Task.checkCancellation()
                guard activity.activityState == .active || activity.activityState == .stale else { return }
                let ticket = try await relayTicket(token: token, kind: "liveactivity", computerId: activity.attributes.computerId)
                try Task.checkCancellation()
                try await client.registerActivity(botId: activity.attributes.botId, ticket: ticket)
                return
            } catch is CancellationError {
                return
            } catch {
                log.error("Live activity registration failed: \(error.localizedDescription)")
                guard attempt < 2 else { return }
                do { try await Task.sleep(for: .seconds(attempt + 1)) } catch { return }
            }
        }
    }

    /// Local updates while the app is open; the computer pushes them otherwise.
    func update(_ ref: BotReference, bot: Bot) {
        guard let current = Self.find(ref) else { return }
        // Until the computer starts on the message, an idle bot just hasn't begun yet.
        let local = ["sending", "queued"].contains(current.content.state.status)
        guard !local || bot.isWorking else { return }
        let state = BotActivityAttributes.ContentState(
            status: bot.status,
            // ACP activity is already visible in the app. Show it in the local Live Activity
            // while this phone is connected; APNs payloads continue to contain no free text.
            activity: bot.activity,
            startedAt: bot.startedAt.map(Date.init(milliseconds:))
        )
        let working = bot.isWorking
        let client = clients[ref.computerId]
        Task.detached { await Self.apply(ref, state: state, end: !working, client: client) }
    }

    private nonisolated static func apply(_ ref: BotReference, state: BotActivityAttributes.ContentState, end: Bool, client: HostClient?) async {
        guard let activity = find(ref) else { return }
        if end {
            await activity.end(.init(state: state, staleDate: nil), dismissalPolicy: .after(.now + 60))
            await unregister(activity.attributes, client: client)
        } else {
            await activity.update(.init(state: state, staleDate: .now + 15 * 60))
        }
    }

    /// Best effort: the host drops a stale registration on its own when APNs refuses it, so a failure is only logged.
    private nonisolated static func unregister(_ attributes: BotActivityAttributes, client: HostClient?) async {
        guard let client else { return }
        do { try await client.unregisterActivity(botId: attributes.botId) } catch {
            log.error("Live activity unregister failed: \(error.localizedDescription)")
        }
    }
}
