import SwiftUI

private enum Pane: Hashable {
    case detail
    case form(String?)  // id being edited, nil = new
    case settings
}

/// The window: the tunnels (on this Mac and in the Cloudflare account) in a sidebar, and next to
/// it the detail of one, the form to add or edit one, or the settings.
struct MainWindow: View {
    let model: TunnelbarModel
    @State private var selected: String?
    @State private var previous: String?
    /// The tunnel that was selected when the settings (or a new form) took the list's selection.
    @State private var resume: String?
    @State private var restoring = false
    @State private var pane: Pane = .detail
    @State private var pendingPane: Pane?
    @State private var query = ""
    @State private var formDirty = false
    @State private var askDiscard = false

    var body: some View {
        NavigationSplitView {
            sidebar.navigationSplitViewColumnWidth(min: 260, ideal: 300, max: 420)
        } detail: {
            VStack(spacing: 0) {
                banners
                right
            }
        }
        .toolbar {
            ToolbarItemGroup {
                Button { request(.form(nil)) } label: { Label(L("panel.add"), systemImage: "plus") }
                    .keyboardShortcut("n").disabled(!model.coreReady).help(L("panel.add"))
                Button { model.refreshRemote() } label: { Label(L("remote.refresh"), systemImage: "arrow.clockwise") }
                    .keyboardShortcut("r").disabled(!model.hasRemoteSource).help(L("remote.refresh"))
                // Same button in and out: the gear opens the settings and closes them again.
                Button { request(pane == .settings ? .detail : .settings) } label: {
                    Label(L("settings.title"), systemImage: "gearshape")
                }
                .keyboardShortcut(",").help(L("settings.title"))
            }
        }
        .frame(minWidth: 760, minHeight: 480)
        .onAppear {
            // First launch: nothing configured yet, so start with the configuration.
            if !model.credentialsReady && model.tunnels.isEmpty { show(.settings) }
            apply(model.windowTarget)
            // No `NSApp.activate` here: opened at login, the window must not take the focus. The
            // panel activates the app itself when it asks for the window.
        }
        // The panel asks for a tunnel or the settings while the window is already open.
        .onChange(of: model.windowTarget) { _, target in apply(target) }
        .onChange(of: selected) { old, _ in
            if restoring {
                restoring = false
                return
            }
            if case .detail = pane { return }
            previous = old
            pendingPane = nil
            request(.detail, byClicking: true)
        }
        .confirmationDialog(L("form.dirty.title"), isPresented: $askDiscard, titleVisibility: .visible) {
            Button(L("form.dirty.discard"), role: .destructive) {
                formDirty = false
                show(pendingPane ?? .detail)
                pendingPane = nil
            }
            Button(L("form.dirty.keep"), role: .cancel) {
                // A click on another tunnel is undone; a request for another pane is dropped.
                if pendingPane == nil {
                    restoring = true
                    selected = previous
                }
                pendingPane = nil
            }
        }
    }

    /// Goes to another pane, asking first when a form would lose what was typed.
    private func request(_ next: Pane, byClicking: Bool = false) {
        // Already there: nothing to switch, and nothing to discard.
        guard next != pane else { return }
        if case .form = pane, formDirty {
            pendingPane = byClicking ? nil : next
            askDiscard = true
        } else {
            show(next)
        }
    }

    /// Switches pane. The settings and a new form are not about any tunnel, so the list is
    /// deselected: clicking a tunnel, even the one that was selected before, then always leaves them.
    private func show(_ next: Pane) {
        pane = next
        switch next {
        case .settings, .form(nil):
            if selected != nil {
                resume = selected
                restoring = true
                selected = nil
            }
        case .detail:
            if selected == nil, let resume {
                restoring = true
                selected = resume
            }
        case .form: break
        }
    }

    private func apply(_ target: WindowTarget?) {
        guard let target else { return }
        formDirty = false
        switch target {
        case .tunnel(let id):
            pane = .detail
            selected = id
        case .settings:
            show(.settings)
        }
        model.windowTarget = nil
    }

    // MARK: Sidebar

    private var matches: [TunnelEntry] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return model.entries }
        return model.entries.filter { entry in
            let spec = entry.local?.spec
            return [entry.name, spec?.hostname ?? "", spec?.target ?? "", spec?.forwardResourceName ?? "", spec?.origin?.resourceName ?? ""]
                .contains { $0.lowercased().contains(q) }
        }
    }

    private var sidebar: some View {
        let found = matches
        return List(selection: $selected) {
            group(L("list.section.live"), found.filter { $0.local != nil && $0.isLive })
            group(L("list.section.stopped"), found.filter { $0.local != nil && !$0.isLive })
            group(L("list.section.cloud"), found.filter { $0.local == nil })
        }
        .searchable(text: $query, placement: .sidebar, prompt: L("list.search"))
        .overlay {
            if model.entries.isEmpty {
                ContentUnavailableView {
                    Label(L("list.empty.title"), systemImage: "bolt.horizontal")
                } description: {
                    Text(L("list.empty.body"))
                } actions: {
                    Button(L("panel.add")) { request(.form(nil)) }.disabled(!model.coreReady)
                    if !model.credentialsReady { Button(L("list.setup")) { request(.settings) } }
                }
            } else if found.isEmpty {
                ContentUnavailableView(L("list.noMatch", query), systemImage: "magnifyingglass")
            }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(alignment: .leading, spacing: 6) {
                CloudStatus(model: model)
                Legend()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(8)
        }
    }

    @ViewBuilder private func group(_ title: String, _ entries: [TunnelEntry]) -> some View {
        if !entries.isEmpty {
            Section(title) {
                ForEach(entries) { entry in EntryRow(entry: entry).tag(entry.id) }
            }
        }
    }

    // MARK: Detail

    @ViewBuilder private var banners: some View {
        if let error = model.startError {
            Banner(text: L("banner.coreFailed", error), isError: true)
            Divider()
        }
        if let notice = model.notice {
            Banner(text: notice.text, isError: notice.isError, dismiss: { model.dismissNotice() })
            Divider()
        }
        // Without cloudflared nothing can start: the way to get it is here, not only in the settings.
        if model.coreReady && model.cloudflaredPath == nil && pane != .settings {
            InstallPrompt(model: model).padding(8).frame(maxWidth: .infinity, alignment: .leading).background(.quaternary)
            Divider()
        }
    }

    @ViewBuilder private var right: some View {
        switch pane {
        case .settings:
            VStack(spacing: 0) {
                // Always visible, so that there is a way out however long the settings are.
                HStack {
                    Spacer()
                    Button(L("settings.done")) { show(.detail) }
                        .keyboardShortcut(.cancelAction)
                        .help(L("settings.done"))
                }
                .padding(.horizontal, 16).padding(.vertical, 8)
                Divider()
                ScrollView { SettingsView(model: model).frame(maxWidth: 560, alignment: .leading).padding(4) }
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        case .form(let id):
            TunnelForm(
                model: model, editing: model.tunnels.first { $0.spec.id == id }?.spec,
                dirty: $formDirty,
                done: { created in
                    formDirty = false
                    pane = .detail
                    if let created {
                        resume = nil
                        selected = created
                    } else {
                        show(.detail)
                    }
                },
                openSettings: { formDirty = false; show(.settings) }
            )
            // Another tunnel, or a new one: a fresh form, not the typed state of the last one.
            .id(pane)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity, alignment: .leading)
        case .detail:
            if let entry = model.entries.first(where: { $0.id == selected }) {
                if let tunnel = entry.local {
                    TunnelDetail(model: model, tunnel: tunnel, cloud: entry.cloud, edit: { request(.form(tunnel.spec.id)) })
                } else if let cloud = entry.cloud {
                    CloudDetail(model: model, cloud: cloud)
                }
            } else {
                ContentUnavailableView(L("window.pick"), systemImage: "sidebar.left")
            }
        }
    }
}

private struct TunnelDetail: View {
    let model: TunnelbarModel
    let tunnel: TunnelView
    let cloud: RemoteTunnelView?
    let edit: () -> Void
    @State private var confirmingDelete = false
    @State private var confirmingRemove = false

    private var spec: SpecView { tunnel.spec }
    private var pending: Pending? { model.pending[spec.id] }

    /// How long this tunnel may go without traffic: its own setting, else the global one.
    private var idleText: String {
        if tunnel.idleMinutes == 0 { return L("detail.idleNever") }
        let minutes = String(tunnel.idleMinutes)
        return spec.idleMinutes == nil ? L("detail.idleDefault", minutes) : L("detail.idleOwn", minutes)
    }

    var body: some View {
        VStack(spacing: 0) {
            header.padding(16)
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    body_
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .confirmationDialog(L("row.deleteTitle", spec.name), isPresented: $confirmingDelete, titleVisibility: .visible) {
            // What there is to delete in Cloudflare is the core's fact. Without any (a Forward),
            // deleting is forgetting.
            if spec.remoteBacked {
                Button(L("row.deleteYes"), role: .destructive) { model.deleteRemoteBacked(spec) }
                Button(L("row.forget")) { model.forget(spec.id) }
            } else {
                Button(L("row.deleteForwardYes"), role: .destructive) { model.forget(spec.id) }
            }
            Button(L("form.cancel"), role: .cancel) {}
        } message: {
            Text(spec.remoteBacked ? deleteMessage : L("row.deleteConfirmForward"))
        }
        .confirmationDialog(L("row.removeTitle", spec.name), isPresented: $confirmingRemove, titleVisibility: .visible) {
            Button(L("row.remove"), role: .destructive) { model.forget(spec.id) }
            Button(L("form.cancel"), role: .cancel) {}
        } message: {
            Text(L("row.removeConfirm"))
        }
    }

    /// Says everything the deletion removes, so that nothing goes unannounced.
    private var deleteMessage: String {
        if spec.kind != .managed { return L("row.deleteConfirmNamed", spec.hostname) }
        let base = L("row.deleteConfirm", spec.hostname)
        return spec.inCluster ? base + " " + L("row.deleteCluster") : base
    }

    private var header: some View {
        HStack(spacing: 10) {
            StateGlyph(local: tunnel, cloud: cloud, pending: pending).scaleEffect(1.2)
            Text(spec.name).font(.title2).fontWeight(.semibold).lineLimit(2).truncationMode(.middle)
                .textSelection(.enabled)
            LocationBadges(local: tunnel, cloud: cloud).font(.body)
            Spacer(minLength: 8)
            Button {
                tunnel.switchedOn ? model.stop(spec.id) : model.start(spec.id)
            } label: {
                if pending == .starting {
                    Label(L("state.starting"), systemImage: "play.fill")
                } else {
                    Label(tunnel.switchedOn ? L("row.stop") : L("row.start"), systemImage: tunnel.switchedOn ? "stop.fill" : "play.fill")
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(pending != nil || (!tunnel.switchedOn && !model.coreReady))
            .fixedSize()
        }
    }

    @ViewBuilder private var body_: some View {
        if spec.kind == .forward { forwardBody } else { tunnelBody }
    }

    /// What a Forward shows: its state in words, what it reaches, where it listens, and when the
    /// idle timeout switches it off. It is local only, and it has no log of its own.
    @ViewBuilder private var forwardBody: some View {
        Text(tunnel.subtitle).foregroundStyle(tunnel.subtitleColor).textSelection(.enabled)
        NoteLabel(
            text: spec.forwardResourceKind == .service
                ? L("detail.forwardService", spec.forwardResourceName, String(spec.forwardRemotePort))
                : L("detail.forwardPod", spec.forwardResourceName, String(spec.forwardRemotePort)),
            systemImage: "shippingbox", tint: .secondary
        ).textSelection(.enabled)
        NoteLabel(text: L("detail.forwardCluster", spec.k8sNamespace, spec.k8sContext), systemImage: "server.rack", tint: .secondary)
            .textSelection(.enabled)
        if let address = tunnel.address {
            HStack {
                Text(address).font(.body.monospacedDigit()).textSelection(.enabled)
                IconButton(title: L("row.copyUrl"), systemImage: "doc.on.doc") { model.copy(address) }
            }
        }
        NoteLabel(text: L("detail.forwardLocalOnly"), systemImage: "lock.fill", tint: .green)
        if let deadline = tunnel.forward?.idleDeadlineUnix {
            IdleCountdown(deadline: deadline)
        } else if tunnel.switchedOn {
            NoteLabel(text: idleText, systemImage: "timer", tint: .secondary)
        }
        HStack {
            Button(L("row.edit"), action: edit).disabled(tunnel.switchedOn || !model.coreReady)
            Button(L("row.deleteMenu"), role: .destructive) { confirmingDelete = true }.disabled(tunnel.switchedOn)
            if tunnel.switchedOn { Text(L("row.stopFirstForward")).font(.subheadline).foregroundStyle(.secondary) }
        }
    }

    @ViewBuilder private var tunnelBody: some View {
        Text(pending?.text ?? tunnel.subtitle).foregroundStyle(pending == nil ? tunnel.subtitleColor : .secondary)
            .textSelection(.enabled)
        if spec.kind == .managed { AccessLine(spec: spec, edit: edit) }
        if spec.kind == .quick {
            if spec.allowedMail.isEmpty {
                NoteLabel(text: L("access.quickPublic"), systemImage: "lock.open.fill", tint: .orange)
            } else {
                NoteLabel(text: L("access.quickProtected", spec.allowedMail.joined(separator: ", ")), systemImage: "lock.fill", tint: .green)
                    .textSelection(.enabled)
            }
        }
        if let origin = spec.origin {
            NoteLabel(
                text: L("detail.via", origin.context, origin.namespace, origin.resourceName, String(origin.port)),
                systemImage: "shippingbox", tint: .secondary
            ).textSelection(.enabled)
            // The tunnel keeps running while the Forward reconnects: requests fail until it has.
            if tunnel.state == .running, case .reconnecting(let reason)? = tunnel.originForward?.state {
                NoteLabel(text: L("chain.reconnecting", reason.text), systemImage: "exclamationmark.triangle.fill", tint: .orange)
            }
        }
        if spec.inCluster {
            NoteLabel(
                text: L("detail.inCluster", spec.k8sNamespace, spec.k8sContext.isEmpty ? L("form.contextCurrent") : spec.k8sContext),
                systemImage: "shippingbox", tint: .secondary)
        }
        if tunnel.switchedOn { NoteLabel(text: idleText, systemImage: "timer", tint: .secondary) }
        if let cloud {
            VStack(alignment: .leading, spacing: 4) {
                NoteLabel(text: L("badge.cloudHealth", cloud.health.text), systemImage: "cloud.fill", tint: cloud.health.color)
                RoutesView(model: model, cloud: cloud)
            }
        }
        if let url = tunnel.url {
            HStack {
                Text(url).textSelection(.enabled)
                IconButton(title: L("row.copyUrl"), systemImage: "doc.on.doc") { model.copy(url) }
                if let link = URL(string: url) {
                    IconButton(title: L("row.open"), systemImage: "safari") { NSWorkspace.shared.open(link) }
                }
            }
        }
        HStack {
            Button(L("row.edit"), action: edit).disabled(tunnel.switchedOn || pending != nil || !model.coreReady)
            if spec.remoteBacked {
                Button(L("row.deleteMenu"), role: .destructive) { confirmingDelete = true }
                    .disabled(tunnel.switchedOn || pending != nil)
            } else {
                Button(L("row.remove")) { confirmingRemove = true }.disabled(tunnel.switchedOn || pending != nil)
            }
            if tunnel.switchedOn { Text(L("row.stopFirst")).font(.subheadline).foregroundStyle(.secondary) }
        }
        if spec.inCluster {
            ClusterLogs(model: model, id: spec.id)
        } else {
            LogSection(model: model, lines: tunnel.logs)
        }
    }
}

/// How long a Forward without a connection has left before the idle timeout switches it off.
private struct IdleCountdown: View {
    let deadline: UInt64

    var body: some View {
        TimelineView(.periodic(from: .now, by: 15)) { context in
            let seconds = Double(deadline) - context.date.timeIntervalSince1970
            NoteLabel(
                text: seconds < 60 ? L("detail.idleCountdownSoon") : L("detail.idleCountdown", String(Int((seconds / 60).rounded(.up)))),
                systemImage: "timer", tint: .secondary)
        }
    }
}

/// A Tunnel that exists in the Cloudflare account but is not saved on this Mac.
private struct CloudDetail: View {
    let model: TunnelbarModel
    let cloud: RemoteTunnelView

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 10) {
                    StateGlyph(local: nil, cloud: cloud).scaleEffect(1.2)
                    Text(cloud.name).font(.title2).fontWeight(.semibold).lineLimit(2).truncationMode(.middle)
                        .textSelection(.enabled)
                    LocationBadges(local: nil, cloud: cloud).font(.body)
                }
                Text(L("badge.cloudHealth", cloud.health.text)).foregroundStyle(.secondary)
                if !cloud.createdAt.isEmpty { Text(L("cloud.created", cloud.createdAt)).font(.subheadline).foregroundStyle(.secondary) }
                Text(L("cloud.notSaved")).font(.subheadline).foregroundStyle(.secondary)
                RoutesView(model: model, cloud: cloud)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Who can reach a Managed tunnel's hostname.
private struct AccessLine: View {
    let spec: SpecView
    let edit: () -> Void

    var body: some View {
        if spec.protectedByAccess {
            NoteLabel(text: L("access.protected", spec.allowedMail.joined(separator: ", ")), systemImage: "lock.fill", tint: .green)
                .textSelection(.enabled)
        } else if spec.public {
            NoteLabel(text: L("access.public"), systemImage: "lock.open.fill", tint: .orange)
        } else {
            HStack {
                NoteLabel(text: L("access.missing"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                Button(L("access.protect"), action: edit).controlSize(.small)
            }
        }
    }
}

/// The pod's own log, re-read while the detail is on screen.
private struct ClusterLogs: View {
    let model: TunnelbarModel
    let id: String
    @State private var lines: [String] = []

    var body: some View {
        LogSection(model: model, lines: lines)
            .task(id: id) {
                while !Task.isCancelled {
                    let next = await model.clusterLogs(id)
                    // Same text: leave it alone, so a selection being made does not jump.
                    if next != lines { lines = next }
                    try? await Task.sleep(for: .seconds(3))
                }
            }
    }
}
