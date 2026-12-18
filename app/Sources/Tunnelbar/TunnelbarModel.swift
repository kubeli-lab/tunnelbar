import AppKit
import Observation
import ServiceManagement

/// One line of the merged list: a Tunnel saved on this Mac, a Tunnel of the Cloudflare account,
/// or both. Which is which, and what is live, is decided by the core (`mergeEntries`).
struct TunnelEntry: Identifiable {
    let id: String
    let local: TunnelView?
    let cloud: RemoteTunnelView?
    /// Runs on this Mac (or in a cluster it was started in), or failed here and needs a look.
    let runsHere: Bool
    /// Runs here, or Cloudflare says it is connected from somewhere.
    let isLive: Bool
    /// An action on the saved tunnel that has been asked for and has not finished.
    let pending: Pending?

    var name: String { local?.spec.name ?? cloud?.name ?? "" }
}

/// A slow action on a saved tunnel, in progress: starting a Domain tunnel fetches its run token
/// first, deleting one is a series of calls to Cloudflare. Until it ends the tunnel shows it and
/// refuses the same action again.
enum Pending {
    case starting
    case deleting

    var text: String { self == .starting ? L("state.starting") : L("state.deleting") }
}

/// Where the menu bar panel sends the user in the window.
enum WindowTarget: Equatable {
    case tunnel(String)  // a TunnelEntry id
    case settings
}

/// A line shown above the content. An error stays until it is dismissed; plain information fades.
struct Notice: Equatable {
    let text: String
    let isError: Bool
}

/// What the Cloudflare side of the list shows.
enum RemoteState {
    case notConfigured  // no API token and no cloudflared login
    case viaCli  // no API token, but the cloudflared login lists the account's tunnels
    case loading
    case loaded
    case failed(String)
}

private final class Listener: TunnelListener {
    let onChange: @Sendable () -> Void
    init(onChange: @escaping @Sendable () -> Void) { self.onChange = onChange }
    func changed() { onChange() }
}

/// Facade of the Rust core for SwiftUI. Every mutation goes through the main thread.
@Observable
@MainActor
final class TunnelbarModel {
    private(set) var tunnels: [TunnelView] = []
    /// What the core says about the saved Tunnels as a whole (icon, watchers, quitting).
    private(set) var summary = SummaryView(
        global: .idle, running: 0, quitStopsTunnels: false, needsIdleWatch: false, hasClusterTunnels: false)
    /// The account's Tunnels (from the API, or from `cloudflared tunnel list`).
    private(set) var remote: [RemoteTunnelView] = []
    /// Saved Tunnels first, then the account's Tunnels this app does not know.
    private(set) var entries: [TunnelEntry] = []
    private(set) var remoteState: RemoteState = .notConfigured
    /// Saved tunnels (by id) with a start or a deletion under way.
    private(set) var pending: [String: Pending] = [:]
    private(set) var accounts: [AccountView] = []
    private(set) var routes: [String: [RouteView]] = [:]
    private(set) var accountId = ""
    private(set) var cloudflaredPath: String?
    private(set) var cloudflaredSetting = ""
    private(set) var hasToken = TokenStore.exists()
    /// An API call can be made (the core decides how: see `credentialsReady`).
    private(set) var credentialsReady = false
    private(set) var startError: String?
    /// Minutes without traffic before a running tunnel is stopped; 0 = never.
    private(set) var idleMinutes = 0
    private(set) var cli = CliStatus(installed: false, loggedIn: false, accountId: "", zoneId: "", sinceUnix: 0, certPath: "")
    private(set) var cloudflaredDownloaded = false
    private(set) var installing = false
    private(set) var installError: String?
    /// The import of Kubeport's Forwards that the user asked for in Settings is running.
    private(set) var importing = false
    /// What the last import asked for in Settings said, kept to show beside its button.
    private(set) var importResult: Notice?
    private(set) var notice: Notice?
    /// Set by the panel, consumed by the window once it has moved there.
    var windowTarget: WindowTarget?

    @ObservationIgnored private var core: Tunnelbar?
    @ObservationIgnored private var idleLoop: Task<Void, Never>?
    @ObservationIgnored private var messageTask: Task<Void, Never>?
    @ObservationIgnored private var quitObserver: NSObjectProtocol?

    init() {
        let listener = Listener { [weak self] in
            Task { @MainActor in self?.reload() }
        }
        do {
            core = try Tunnelbar(
                configPath: ProcessInfo.processInfo.environment["TUNNELBAR_CONFIG"], listener: listener)
        } catch {
            startError = describe(error)
        }
        // `terminate` exits without dropping Rust objects: end the tunnels explicitly.
        quitObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.core?.shutdown() }
        }
        reload()
        refreshRemote()
        importOnFirstLaunch()
    }

    private func rebuildEntries() {
        entries = mergeEntries(tunnels: tunnels, clouds: remote).map { entry in
            let local = entry.local.map { tunnels[Int($0)] }
            return TunnelEntry(
                id: entry.id, local: local, cloud: entry.cloud.map { remote[Int($0)] },
                runsHere: entry.runsHere, isLive: entry.isLive, pending: local.flatMap { pending[$0.spec.id] })
        }
    }

    private func setPending(_ id: String, _ value: Pending?) {
        pending[id] = value
        rebuildEntries()
    }

    private func setRemote(_ list: [RemoteTunnelView]) {
        remote = list
        rebuildEntries()
    }

    /// What the menu bar panel lists: every saved tunnel, the ones that run (or failed) here first,
    /// each with a switch to start or stop it. Tunnels that only exist in the account are not
    /// configuration of this app and stay in the window.
    var panelEntries: [TunnelEntry] {
        let saved = entries.filter { $0.local != nil }
        return saved.filter(\.runsHere) + saved.filter { !$0.runsHere }
    }

    /// The core started: without it nothing can be saved, started or deleted.
    var coreReady: Bool { core != nil }

    /// Saved tunnels that run now.
    var runningCount: Int { Int(summary.running) }

    /// A tunnel started from this Mac dies with the app; one in a cluster keeps running.
    var quitStopsTunnels: Bool { summary.quitStopsTunnels }

    var iconLabel: String {
        switch globalState {
        case .error: L("icon.labelError")
        case .active: L("icon.labelActive", String(runningCount))
        case .idle: L("icon.labelIdle")
        }
    }

    /// Somewhere to list the account's Tunnels from: the settings token or the cloudflared login.
    var hasRemoteSource: Bool { hasToken || cli.loggedIn }

    var globalState: GlobalStateView { summary.global }

    func reload() {
        guard let core else { return }
        let forwardsOn = Set(tunnels.filter { $0.forward != nil && $0.switchedOn }.map(\.spec.id))
        let snapshot = core.snapshot()
        tunnels = snapshot.tunnels
        summary = snapshot.summary
        accountId = snapshot.accountId
        cloudflaredPath = snapshot.cloudflaredPath
        cloudflaredSetting = snapshot.cloudflaredSetting
        cloudflaredDownloaded = snapshot.cloudflaredDownloaded
        cli = snapshot.cli
        idleMinutes = Int(snapshot.idleMinutes)
        credentialsReady = core.credentialsReady(apiToken: TokenStore.read())
        rebuildEntries()
        watchClusters()
        watchIdle()
        announceDisplaced(core.takeDisplaced())
        // The idle watch may stop with the last Forward that ran, before it reported the stop.
        if tunnels.contains(where: { forwardsOn.contains($0.spec.id) && !$0.switchedOn }) {
            Task { await reportIdleStops() }
        }
    }

    /// The core stops what carried no traffic for its whole timeout, and names it here, once.
    private func reportIdleStops() async {
        guard let core else { return }
        let stopped = await Task.detached { core.enforceIdleTimeout() }.value
        guard !stopped.isEmpty else { return }
        showSticky(L("message.idleStopped", stopped.joined(separator: ", ")))
        reload()
    }

    /// A Forward the engine switched off because another one took its local port: said once, and
    /// kept until read, like an idle stop.
    private func announceDisplaced(_ displaced: [DisplacedView]) {
        guard !displaced.isEmpty else { return }
        showSticky(displaced.map { L("message.displaced", $0.stopped, $0.by) }.joined(separator: " "))
    }

    // MARK: Idle timeout

    func setIdleMinutes(_ minutes: Int) {
        guard let core else { return }
        idleMinutes = minutes
        // The core may be waiting on a cluster: not on the main thread.
        Task {
            do { try await Task.detached { try core.setIdleTimeoutMinutes(minutes: UInt32(minutes)) }.value } catch {
                showError(describe(error))
            }
            reload()
        }
    }

    /// While a tunnel runs and a timeout is set, looks at its traffic every 30 seconds; the core
    /// stops the ones that carried none for the whole timeout. Starts and stops by itself.
    private func watchIdle() {
        if !summary.needsIdleWatch {
            idleLoop?.cancel()
            idleLoop = nil
            return
        }
        guard idleLoop == nil, core != nil else { return }
        idleLoop = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                if Task.isCancelled { break }
                await self?.reportIdleStops()
            }
        }
    }

    // MARK: Local tunnels

    /// A Managed Tunnel fetches its run token from Cloudflare first: network, off the main thread.
    func start(_ id: String) {
        guard let core, pending[id] == nil else { return }
        let token = TokenStore.read()
        setPending(id, .starting)
        Task {
            do { try await Task.detached { try core.start(id: id, apiToken: token) }.value } catch { showError(describe(error)) }
            reload()
            setPending(id, nil)
            refreshRemoteSoon()
        }
    }

    private var healthRefresh: Task<Void, Never>?

    /// The health that Cloudflare reports (the cloud) follows a start or a stop a few seconds
    /// late, so the list is read again twice: once the connection is up, once it has settled.
    private func refreshRemoteSoon() {
        healthRefresh?.cancel()
        healthRefresh = Task { [weak self] in
            for delay in [6, 14] {
                try? await Task.sleep(for: .seconds(delay))
                if Task.isCancelled { return }
                self?.refreshRemote()
            }
        }
    }

    /// A tunnel in a cluster is scaled down with `kubectl`: off the main thread.
    func stop(_ id: String) {
        guard let core else { return }
        Task {
            do { try await Task.detached { try core.stop(id: id) }.value } catch { showError(describe(error)) }
            reload()
            refreshRemoteSoon()
        }
    }

    // MARK: Kubernetes

    private var clusterLoop: Task<Void, Never>?

    /// While some tunnel runs in a cluster, re-reads its Deployment every few seconds: the pod can
    /// start, crash or be stopped from outside. Starts and stops by itself.
    func watchClusters() {
        if !summary.hasClusterTunnels {
            clusterLoop?.cancel()
            clusterLoop = nil
            return
        }
        guard clusterLoop == nil, let core else { return }
        clusterLoop = Task { [weak self] in
            while !Task.isCancelled {
                let changed = await Task.detached { core.refreshClusters() }.value
                if changed { self?.reload() }
                try? await Task.sleep(for: .seconds(4))
            }
        }
    }

    // MARK: Detection

    private(set) var detected: [ServiceView] = []
    private(set) var detecting = false
    /// The domain subdomains are suggested under; empty when unknown.
    private(set) var baseDomain = ""

    /// Looks for Docker (Compose) containers publishing a port and for Kubernetes Services, and
    /// suggests a name and a subdomain for each. Read-only.
    func detect() async {
        guard let core, !detecting else { return }
        detecting = true
        let token = TokenStore.read()
        let known = baseDomain
        let domain = known.isEmpty ? await Task.detached { core.suggestDomain(apiToken: token) }.value : known
        baseDomain = domain
        detected = await Task.detached { core.detectServices(baseDomain: domain) }.value
        detecting = false
    }

    var kubectlInstalled: Bool { core?.kubectlInstalled() ?? false }

    func kubeContexts() async -> [String] {
        guard let core else { return [] }
        return (try? await Task.detached { try core.kubeContexts() }.value) ?? []
    }

    func kubeNamespaces(context: String) async throws -> [String] {
        guard let core else { return [] }
        return try await Task.detached { try core.kubeNamespaces(context: context) }.value
    }

    /// What the Forward form reads from the cluster. The first call starts the Forward engine
    /// (about half a second); each one reaches the cluster: never on the main thread.
    func forwardContexts() async throws -> [String] {
        guard let core else { return [] }
        return try await Task.detached { try core.forwardContexts() }.value
    }

    func forwardNamespaces(context: String) async throws -> [String] {
        guard let core else { return [] }
        return try await Task.detached { try core.forwardNamespaces(context: context) }.value
    }

    func forwardTargets(context: String, namespace: String) async throws -> [TargetView] {
        guard let core else { return [] }
        return try await Task.detached { try core.forwardTargets(context: context, namespace: namespace) }.value
    }

    /// The name of another saved entry that keeps this local port (a Forward, or a Managed tunnel that
    /// serves a cluster Service), if there is one. The core decides; this only asks.
    func forwardSharing(port: UInt16, except id: String?) -> String? {
        core?.portConflict(localPort: port, exceptId: id)
    }

    func clusterLogs(_ id: String) async -> [String] {
        guard let core else { return [] }
        return await Task.detached { core.clusterLogs(id: id) }.value
    }

    /// Removes the Tunnel from this app only; a Managed Tunnel stays in Cloudflare.
    func forget(_ id: String) { run { try $0.forget(id: id) } }

    /// Saves a Tunnel, new or edited, whatever its kind. A new Managed Tunnel is created in
    /// Cloudflare (a few seconds, network); the core decides what each kind needs.
    func save(_ spec: SpecView) async throws {
        guard let core else { return }
        let token = TokenStore.read()  // nil: the core falls back to the cloudflared login
        let saved = try await Task.detached { try core.save(apiToken: token, spec: spec) }.value
        if spec.kind == .managed { refreshRemote() }
        // The running process keeps the config it started with.
        if saved.restartNeeded { show(L("notice.restart")) }
        reload()
    }

    /// Deletes what the app created in Cloudflare for this Tunnel, then the Tunnel itself. On
    /// failure it stays saved, so the deletion can be retried.
    func deleteRemoteBacked(_ spec: SpecView) {
        guard let core, pending[spec.id] == nil else { return }
        let token = TokenStore.read()
        setPending(spec.id, .deleting)
        Task {
            do {
                let dnsRemoved = try await Task.detached { try core.deleteRemoteBacked(apiToken: token, id: spec.id) }.value
                if dnsRemoved { show(spec.kind == .managed ? L("notice.deleted") : L("notice.deletedNamed")) } else { showSticky(L("notice.deletedKeepDns", spec.hostname)) }
                refreshRemote()
            } catch {
                showError(describe(error))
            }
            reload()
            setPending(spec.id, nil)
        }
    }

    // MARK: cloudflared login (Named tunnels)

    func logoutCli() {
        run { try $0.cliLogout() }
        if !hasToken { refreshRemote() }
    }

    func copy(_ text: String, notice: String = L("notice.copied")) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        show(notice)
    }

    private func run(_ action: (Tunnelbar) throws -> Void) {
        guard let core else { return }
        do { try action(core) } catch { showError(describe(error)) }
        reload()
    }

    /// Information that fades by itself.
    func show(_ text: String) {
        post(Notice(text: text, isError: false))
        messageTask = Task {
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { notice = nil }
        }
    }

    /// An error: stays until dismissed, so that it cannot be missed.
    func showError(_ text: String) { post(Notice(text: text, isError: true)) }

    /// Information the user has to read, or has to act on: stays until dismissed.
    func showSticky(_ text: String) { post(Notice(text: text, isError: false)) }

    func dismissNotice() {
        messageTask?.cancel()
        notice = nil
    }

    private func post(_ next: Notice) {
        messageTask?.cancel()
        notice = next
        AccessibilityNotification.Announcement(next.text).post()
    }

    // MARK: Cloudflare account

    func saveToken(_ token: String) {
        let trimmed = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        guard TokenStore.save(trimmed) else { return showError(L("error.tokenSave")) }
        hasToken = true
        reload()
        refreshRemote()
    }

    func removeToken() {
        TokenStore.delete()
        hasToken = false
        setRemote([])
        accounts = []
        routes = [:]
        reload()
        refreshRemote()
    }

    func chooseAccount(_ id: String) {
        run { try $0.setAccount(accountId: id) }
        refreshRemote()
    }

    func setCloudflaredPath(_ path: String) { run { try $0.setCloudflaredPath(path: path) } }

    /// Lists the account's Tunnels. The core picks the source (the settings token, else the
    /// cloudflared login) and falls back to `cloudflared tunnel list` when the login's token lacks
    /// a permission. Network calls run off the main thread.
    func refreshRemote() {
        guard let core else { return }
        let token = TokenStore.read()
        if case .notConfigured = remoteState {} else { remoteState = .loading }
        Task {
            do {
                let listing = try await Task.detached { try core.listRemote(apiToken: token) }.value
                switch listing.kind {
                case .notConfigured:
                    setRemote([])
                    remoteState = .notConfigured
                case .needsAccount:
                    accounts = listing.accounts
                    setRemote([])
                    remoteState = .failed(L("remote.chooseAccount"))
                case .api:
                    setRemote(listing.tunnels)
                    remoteState = .loaded
                case .viaCli:
                    setRemote(listing.tunnels)
                    remoteState = .viaCli
                }
                reload()  // the core may have chosen the only account
            } catch {
                setRemote([])
                remoteState = .failed(describe(error))
            }
        }
    }

    func loadAccounts() {
        guard let core, let token = TokenStore.read() else { return }
        Task {
            do {
                accounts = try await Task.detached { try core.fetchAccounts(apiToken: token) }.value
            } catch {
                showError(describe(error))
            }
        }
    }

    func loadRoutes(_ tunnelId: String) {
        guard let core, routes[tunnelId] == nil else { return }
        let token = TokenStore.read()
        Task {
            do {
                routes[tunnelId] = try await Task.detached {
                    try core.fetchRoutes(apiToken: token, tunnelId: tunnelId)
                }.value
            } catch {
                showError(describe(error))
            }
        }
    }

    // MARK: cloudflared installation

    /// Opens Cloudflare's "create API token" page with Tunnelbar's permissions ticked.
    func openTokenPage() {
        guard let url = URL(string: tokenTemplateUrl()) else { return }
        NSWorkspace.shared.open(url)
    }

    /// Downloads `cloudflared` from Cloudflare's release, checks it and points the core at it.
    func installCloudflared() {
        guard let core, !installing else { return }
        installing = true
        installError = nil
        Task {
            do {
                let version = try await Task.detached { try core.installCloudflared() }.value
                installing = false
                show(L("install.done", version))
                reload()
            } catch {
                installing = false
                installError = describe(error)
            }
        }
    }

    // MARK: Kubeport import

    /// The first time the app runs, the Forwards of a Kubeport configuration come in. The core
    /// remembers it ran, so this does nothing on the next launches. It reads a file: not on the
    /// main thread. Nothing is shown when nothing came in.
    private func importOnFirstLaunch() {
        guard let core else { return }
        Task {
            do {
                guard let report = try await Task.detached(operation: { try core.importKubeportOnFirstLaunch() }).value
                else { return }
                reload()
                if let text = report.launchNotice { showSticky(text) }
            } catch {
                showError(describe(error))
            }
        }
    }

    /// The button in Settings: the same import, on demand, and what it did.
    func importKubeport() {
        guard let core, !importing else { return }
        importing = true
        importResult = nil
        Task {
            do {
                let report = try await Task.detached { try core.importKubeport(path: nil) }.value
                importResult = Notice(text: report.summary, isError: false)
            } catch {
                importResult = Notice(text: describe(error), isError: true)
            }
            importing = false
            reload()
        }
    }

    // MARK: Login item

    var launchAtLogin: Bool {
        get { SMAppService.mainApp.status == .enabled }
        set {
            do {
                if newValue { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            } catch {
                showError(error.localizedDescription)
            }
        }
    }

    func quit() {
        core?.shutdown()
        NSApplication.shared.terminate(nil)
    }
}
