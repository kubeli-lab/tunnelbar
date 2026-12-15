import AppKit
import Observation
import ServiceManagement

/// Overall state shown by the menu bar icon.
enum GlobalState {
    case idle  // no tunnel running
    case active  // at least one running, none failed
    case error  // at least one failed
}

/// One line of the merged list: a Tunnel saved on this Mac, a Tunnel of the Cloudflare account,
/// or both (matched by Tunnel id; an older Named tunnel run by name matches on that name).
struct TunnelEntry: Identifiable {
    let id: String
    let local: TunnelView?
    let cloud: RemoteTunnelView?

    var name: String { local?.spec.name ?? cloud?.name ?? "" }

    /// Runs on this Mac (or in a cluster it was started in), or failed here and needs a look.
    var runsHere: Bool {
        guard let local else { return false }
        if local.active { return true }
        if case .failed = local.state { return true }
        return false
    }

    /// Runs here, or Cloudflare says it is connected from somewhere.
    var isLive: Bool {
        if let local {
            if local.active { return true }
            if case .failed = local.state { return true }
        }
        return cloud?.health == .healthy || cloud?.health == .degraded
    }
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
    private(set) var remote: [RemoteTunnelView] = []
    private(set) var remoteState: RemoteState = .notConfigured
    private(set) var cliTunnels: [CliTunnelView] = []
    private(set) var accounts: [AccountView] = []
    private(set) var routes: [String: [RouteView]] = [:]
    private(set) var accountId = ""
    private(set) var cloudflaredPath: String?
    private(set) var cloudflaredSetting = ""
    private(set) var hasToken = TokenStore.exists()
    private(set) var startError: String?
    /// Minutes without traffic before a running tunnel is stopped; 0 = never.
    private(set) var idleMinutes = 30
    private(set) var cli = CliStatus(installed: false, loggedIn: false, accountId: "", zoneId: "", sinceUnix: 0)
    private(set) var cloudflaredDownloaded = false
    private(set) var installing = false
    private(set) var installError: String?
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
    }

    /// The account's Tunnels: from the API, or, as a fallback, from `cloudflared tunnel list`
    /// (no health or routes there, only whether a connector is running).
    var cloudTunnels: [RemoteTunnelView] {
        if case .viaCli = remoteState {
            return cliTunnels.map {
                RemoteTunnelView(
                    id: $0.id, name: $0.name, health: $0.connections > 0 ? .healthy : .inactive,
                    remotelyManaged: false, createdAt: $0.createdAt)
            }
        }
        return remote
    }

    /// Saved Tunnels first, in config order, then the account's Tunnels this app does not know.
    var entries: [TunnelEntry] {
        let clouds = cloudTunnels
        var used = Set<String>()
        var result = tunnels.map { tunnel -> TunnelEntry in
            let spec = tunnel.spec
            let match =
                clouds.first { !spec.tunnelId.isEmpty && $0.id == spec.tunnelId }
                ?? (spec.kind == .named && !spec.drivenNamed ? clouds.first { $0.name == spec.target } : nil)
            if let match { used.insert(match.id) }
            return TunnelEntry(id: spec.id, local: tunnel, cloud: match)
        }
        result += clouds.filter { !used.contains($0.id) }.map { TunnelEntry(id: "cloud-" + $0.id, local: nil, cloud: $0) }
        return result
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
    var runningCount: Int { tunnels.filter(\.active).count }

    /// A tunnel started from this Mac dies with the app; one in a cluster keeps running.
    var quitStopsTunnels: Bool { tunnels.contains { $0.active && !$0.spec.inCluster } }

    var iconLabel: String {
        switch globalState {
        case .error: L("icon.labelError")
        case .active: L("icon.labelActive", String(runningCount))
        case .idle: L("icon.labelIdle")
        }
    }

    /// An API call can be made: with the settings token (and a chosen account), or with the
    /// cloudflared login, which carries its own account and zone.
    var credentialsReady: Bool { hasToken ? !accountId.isEmpty : cli.loggedIn }

    var globalState: GlobalState {
        if tunnels.contains(where: { if case .failed = $0.state { true } else { false } }) { return .error }
        return tunnels.contains { $0.state == .running || $0.state == .starting } ? .active : .idle
    }

    func reload() {
        guard let core else { return }
        tunnels = core.tunnels()
        accountId = core.accountId()
        cloudflaredPath = core.cloudflaredPath()
        cloudflaredSetting = core.cloudflaredSetting()
        cloudflaredDownloaded = core.cloudflaredIsDownloaded()
        cli = core.cliStatus()
        idleMinutes = Int(core.idleTimeoutMinutes())
        watchClusters()
        watchIdle()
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
        // Some running tunnel has a timeout: its own, else the app-wide one.
        let needed = tunnels.contains { $0.active && ($0.spec.idleMinutes ?? UInt32(idleMinutes)) > 0 }
        if !needed {
            idleLoop?.cancel()
            idleLoop = nil
            return
        }
        guard idleLoop == nil, let core else { return }
        idleLoop = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                if Task.isCancelled { break }
                let stopped = await Task.detached { core.enforceIdleTimeout() }.value
                if !stopped.isEmpty {
                    self?.showSticky(L("message.idleStopped", stopped.joined(separator: ", ")))
                    self?.reload()
                }
            }
        }
    }

    // MARK: Local tunnels

    /// A Managed Tunnel fetches its run token from Cloudflare first: network, off the main thread.
    func start(_ id: String) {
        guard let core else { return }
        let token = TokenStore.read()
        Task {
            do { try await Task.detached { try core.start(id: id, apiToken: token) }.value } catch { showError(describe(error)) }
            reload()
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

    func stop(_ id: String) {
        guard let core else { return }
        guard tunnels.first(where: { $0.spec.id == id })?.spec.inCluster == true else {
            core.stop(id: id)
            return refreshRemoteSoon()
        }
        Task {
            do { try await Task.detached { try core.stopInCluster(id: id) }.value } catch { showError(describe(error)) }
            reload()
            refreshRemoteSoon()
        }
    }

    // MARK: Kubernetes

    private var clusterLoop: Task<Void, Never>?

    /// While some tunnel runs in a cluster, re-reads its Deployment every few seconds: the pod can
    /// start, crash or be stopped from outside. Starts and stops by itself.
    func watchClusters() {
        let needed = tunnels.contains { $0.spec.inCluster }
        if !needed {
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

    func clusterLogs(_ id: String) async -> [String] {
        guard let core else { return [] }
        return await Task.detached { core.clusterLogs(id: id) }.value
    }

    /// Removes the Tunnel from this app only; a Managed Tunnel stays in Cloudflare.
    func forget(_ id: String) { run { try $0.delete(id: id) } }

    /// Deletes a Managed Tunnel, its DNS record and the Tunnel in Cloudflare. On failure it stays
    /// saved, so the deletion can be retried.
    func deleteManaged(_ id: String) {
        guard let core else { return }
        let token = TokenStore.read()
        Task {
            do {
                try await Task.detached { try core.deleteManaged(apiToken: token, id: id) }.value
                show(L("notice.deleted"))
                refreshRemote()
            } catch {
                showError(describe(error))
            }
            reload()
        }
    }

    /// Saves a Tunnel. A new Managed Tunnel is created in Cloudflare (a few seconds, network);
    /// editing one updates the service its hostname points at.
    func save(_ spec: SpecView, isNew: Bool) async throws {
        guard let core else { return }
        if spec.kind == .managed {
            let token = TokenStore.read()  // nil: the core falls back to the cloudflared login
            if isNew {
                _ = try await Task.detached { try core.createManaged(apiToken: token, spec: spec) }.value
            } else {
                try await Task.detached {
                    try core.updateManaged(apiToken: token, id: spec.id, service: spec.target)
                }.value
                // Who may reach the hostname: only touched when it changed.
                let before = tunnels.first { $0.spec.id == spec.id }?.spec
                if before?.allowedMail != spec.allowedMail || before?.public != spec.public {
                    _ = try await Task.detached {
                        try core.protectManaged(apiToken: token, id: spec.id, mails: spec.allowedMail, public: spec.public)
                    }.value
                }
                if before?.idleMinutes != spec.idleMinutes {
                    try core.setTunnelIdle(id: spec.id, minutes: spec.idleMinutes)
                }
            }
            refreshRemote()
        } else if spec.kind == .named && (isNew || spec.drivenNamed) {
            if isNew {
                _ = try await Task.detached { try core.createNamed(spec: spec) }.value
            } else {
                try core.updateNamed(id: spec.id, service: spec.target)
                if tunnels.first(where: { $0.spec.id == spec.id })?.spec.idleMinutes != spec.idleMinutes {
                    try core.setTunnelIdle(id: spec.id, minutes: spec.idleMinutes)
                }
                // The running process keeps the config it started with.
                if tunnels.first(where: { $0.spec.id == spec.id })?.state == .running { show(L("notice.restart")) }
            }
        } else {
            try core.save(spec: spec)
        }
        reload()
    }

    /// Deletes what the app created in Cloudflare for this Tunnel, then the Tunnel itself.
    func deleteRemoteBacked(_ spec: SpecView) {
        if spec.kind == .managed { return deleteManaged(spec.id) }
        guard let core else { return }
        let token = TokenStore.read()
        Task {
            do {
                let dnsRemoved = try await Task.detached { try core.deleteNamed(id: spec.id, apiToken: token) }.value
                if dnsRemoved { show(L("notice.deleted")) } else { showSticky(L("notice.deletedKeepDns", spec.hostname)) }
                refreshRemote()
            } catch {
                showError(describe(error))
            }
            reload()
        }
    }

    // MARK: cloudflared login (Named tunnels)

    /// Opens the browser for `cloudflared tunnel login`; returns when a domain was authorized.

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
        guard TokenStore.save(trimmed) else { return showError(L("error.keychain")) }
        hasToken = true
        refreshRemote()
    }

    func removeToken() {
        TokenStore.delete()
        hasToken = false
        remote = []
        accounts = []
        routes = [:]
        refreshRemote()
    }

    func chooseAccount(_ id: String) {
        run { try $0.setAccount(accountId: id) }
        refreshRemote()
    }

    func setCloudflaredPath(_ path: String) { run { try $0.setCloudflaredPath(path: path) } }

    /// Lists the account's named Tunnels. The settings token is used when there is one, otherwise
    /// the cloudflared login's. Network calls run off the main thread.
    func refreshRemote() {
        guard let core else { return }
        let token = TokenStore.read()
        guard token != nil || cli.loggedIn else {
            cliTunnels = []
            remote = []
            remoteState = .notConfigured
            return
        }
        remoteState = .loading
        let saved = accountId
        Task {
            do {
                // With the settings token, the account must be chosen; the certificate implies it.
                if token != nil && saved.isEmpty {
                    let list = try await Task.detached { try core.fetchAccounts(apiToken: token) }.value
                    accounts = list
                    guard list.count == 1 else {
                        remote = []
                        remoteState = .failed(L("remote.chooseAccount"))
                        return
                    }
                    try core.setAccount(accountId: list[0].id)
                    reload()
                }
                let list = try await Task.detached { try core.fetchRemoteTunnels(apiToken: token) }.value
                remote = list
                remoteState = .loaded
                reload()
            } catch {
                // The certificate's token may lack a permission: the CLI can still list the tunnels.
                if token == nil && cli.loggedIn {
                    await listViaCli(core)
                } else {
                    remote = []
                    remoteState = .failed(describe(error))
                }
            }
        }
    }

    private func listViaCli(_ core: Tunnelbar) async {
        do {
            cliTunnels = try await Task.detached { try core.cliTunnels() }.value
            remote = []
            remoteState = .viaCli
        } catch {
            cliTunnels = []
            remoteState = .failed(describe(error))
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
        guard let core, let url = URL(string: core.tokenTemplateUrl()) else { return }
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
