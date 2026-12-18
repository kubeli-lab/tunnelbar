import SwiftUI

/// What a Quick or Managed tunnel serves: something that answers on this Mac, or a Service of a
/// cluster that TunnelBar reaches through a Forward of its own.
private enum Served: Hashable {
    case address
    case service
}

/// Add or edit a saved Tunnel. Validation lives in the core: its message is shown as is.
struct TunnelForm: View {
    let model: TunnelbarModel
    let editing: SpecView?
    /// Something typed that closing would lose.
    @Binding var dirty: Bool
    /// Leaves the form; with the id of the tunnel that was just saved, if any.
    let done: (String?) -> Void
    let openSettings: () -> Void

    @State private var name = ""
    @State private var kind: KindView = .managed
    @State private var target = ""
    @State private var hostname = ""
    @State private var mails = ""
    @State private var isPublic = false
    /// nil = the app-wide timeout; 0 = never stop this tunnel.
    @State private var idleChoice: UInt32?
    @State private var inCluster = false
    @State private var context = ""
    @State private var namespace = ""
    @State private var contexts: [String] = []
    @State private var namespaces: [String] = []
    @State private var clusterError: String?
    @State private var forward = ForwardDraft()
    @State private var serves = Served.address
    /// The cluster side of a cluster origin. Its local port is the one a Managed tunnel keeps.
    @State private var originDraft = ForwardDraft()
    @State private var changingPort = false
    @State private var savedPortBusy = false
    /// The name was typed: it no longer follows the Service chosen.
    @State private var nameTyped = false
    @State private var error: String?
    @State private var busy = false
    /// The id a new tunnel gets, fixed for the life of the form.
    @State private var newId = UUID().uuidString
    @State private var askDiscard = false

    /// A tunnel created by the app exists in Cloudflare: its name and hostname cannot change here.
    private var lockedIdentity: Bool { editing?.remoteBacked ?? false }
    /// An older Named tunnel the app did not create: only run by name.
    private var legacyNamed: Bool { kind == .named && editing != nil && !(editing?.drivenNamed ?? false) }
    private var managedReady: Bool { model.credentialsReady }
    private var isForward: Bool { kind == .forward }
    /// What the core makes of the draft: it serves a cluster Service (only a Quick or a Managed tunnel
    /// can, and the Service replaces the URL). The core decides; the form only reads.
    private var usesService: Bool { specFacts(spec: draft).chained }
    /// The choice to run `cloudflared` in the cluster counts for a Managed tunnel that does not
    /// serve a Service: a cluster origin and `cloudflared` in a cluster exclude each other.
    private var runsInCluster: Bool { kind == .managed && inCluster && !usesService }
    /// A Managed tunnel keeps the port the core chose when it was saved.
    private var savedPort: UInt16 { editing?.origin?.localPort ?? 0 }
    /// What the user typed over the saved port is not a port.
    private var badPort: Bool {
        let typed = originDraft.localPort.trimmingCharacters(in: .whitespaces)
        return kind == .managed && usesService && changingPort && !typed.isEmpty && originDraft.stored == 0
    }

    // MARK: Validation (what the core would refuse anyway, said before the round trip)

    private var trimmedName: String { name.trimmingCharacters(in: .whitespaces) }
    private var trimmedTarget: String { target.trimmingCharacters(in: .whitespaces) }
    private var trimmedHostname: String { hostname.trimmingCharacters(in: .whitespaces).lowercased() }

    /// Everything typed, whatever the kind: the core drops what the kind does not use.
    private var typed: SpecView {
        SpecView(
            id: editing?.id ?? newId, name: name, kind: kind, target: target,
            allowedMail: mails.split(separator: ",").map(String.init), hostname: hostname,
            accountId: editing?.accountId ?? "", tunnelId: editing?.tunnelId ?? "", zoneId: editing?.zoneId ?? "",
            dnsRecordId: editing?.dnsRecordId ?? "", accessAppId: editing?.accessAppId ?? "",
            public: isPublic,
            // One cluster field serves two things: the Forward's cluster, or the one `cloudflared` runs in.
            k8sContext: isForward ? forward.context : inCluster ? context : "",
            k8sNamespace: isForward ? forward.namespace : inCluster ? namespace : "",
            forwardResourceKind: forward.kind, forwardResourceName: forward.name,
            forwardRemotePort: forward.remote, forwardLocalPort: forward.local,
            origin: serves == .service ? typedOrigin : nil,
            configPath: editing?.configPath ?? "", idleMinutes: idleChoice)
    }

    /// The spec to validate and to save: as typed, minus what its kind does not use.
    private var draft: SpecView { specForKind(spec: typed) }

    /// The Service chosen. A Managed tunnel sends back the port the core saved; a Quick tunnel keeps
    /// none, and the core picks it at each start.
    private var typedOrigin: ClusterOriginView {
        ClusterOriginView(
            context: originDraft.context, namespace: originDraft.namespace, resourceKind: originDraft.kind,
            resourceName: originDraft.name, port: originDraft.remote, localPort: originDraft.stored)
    }

    /// The first thing that stops the form from being saved, in words; nil when it can be.
    /// The rules are the core's (`specProblem`); only the namespace toggle is the form's own.
    private var problem: String? {
        switch specProblem(spec: draft, creating: editing == nil) {
        case .name: return L("form.invalid.name")
        case .target:
            return isForward ? L("form.invalid.forwardTarget") : usesService ? L("form.invalid.originTarget") : L("form.invalid.target")
        case .context: return L("form.invalid.context")
        case .namespace: return L("form.invalid.namespace")
        case .port: return L("form.invalid.port")
        case .hostname: return L("form.invalid.hostname")
        case .mails: return L("form.invalid.mails")
        case nil: break
        }
        if runsInCluster && namespace.isEmpty { return L("form.invalid.namespace") }
        if badPort { return L("form.invalid.port") }
        return nil
    }

    /// Something was typed or changed: leaving would lose it.
    private var isDirty: Bool {
        if isForward {
            // The context and namespace are filled in by themselves: only a choice of the user counts.
            guard let editing else { return !(trimmedName.isEmpty && forward.name.isEmpty && forward.remotePort.isEmpty && forward.localPort.isEmpty) }
            return trimmedName != editing.name || forward != ForwardDraft(editing) || idleChoice != editing.idleMinutes
        }
        guard let editing else {
            return !(trimmedName.isEmpty && trimmedTarget.isEmpty && trimmedHostname.isEmpty && mails.isEmpty && originDraft.name.isEmpty)
        }
        return trimmedName != editing.name || trimmedTarget != editing.target || trimmedHostname != editing.hostname
            || originChanged(from: editing)
            || mails.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                != editing.allowedMail
            || isPublic != editing.public || idleChoice != editing.idleMinutes
    }

    /// Another Service, another port, or a URL instead of the Service (or the other way round).
    private func originChanged(from editing: SpecView) -> Bool {
        guard usesService else { return editing.origin != nil }
        guard let saved = editing.origin else { return true }
        return originDraft != ForwardDraft(origin: saved)
    }

    private var canSave: Bool {
        if busy || !model.coreReady || problem != nil { return false }
        if kind == .managed && (!managedReady || (runsInCluster && !model.kubectlInstalled)) { return false }
        if kind == .named && !model.cli.installed && !legacyNamed { return false }
        return true
    }

    // MARK: Body

    var body: some View {
        Form {
            Section {
                Text(title).font(.headline)
                if editing == nil {
                    Picker(L("form.kind"), selection: $kind) {
                        Text(L("kind.managed")).tag(KindView.managed)
                        Text(L("kind.quick")).tag(KindView.quick)
                        Text(L("kind.forward")).tag(KindView.forward)
                    }
                    .pickerStyle(.segmented)
                    Text(kindHelp).font(.subheadline).foregroundStyle(.secondary)
                }
            }
            if editing == nil && !isForward { detectedList }
            Section {
                TextField(L("form.name"), text: typedName, prompt: Text(isForward ? L("form.name.promptForward") : L("form.name.prompt")))
                    .disabled(lockedIdentity)
                fields
            }
            Section { idlePicker }
        }
        .formStyle(.grouped)
        .safeAreaInset(edge: .bottom, spacing: 0) { footer }
        .onChange(of: isDirty) { _, value in dirty = value }
        .onAppear {
            guard let editing else { return }
            name = editing.name
            kind = editing.kind
            target = editing.target
            hostname = editing.hostname
            mails = editing.allowedMail.joined(separator: ", ")
            isPublic = editing.public
            idleChoice = editing.idleMinutes
            inCluster = editing.inCluster
            context = editing.k8sContext
            namespace = editing.k8sNamespace
            forward = ForwardDraft(editing)
            if let saved = editing.origin {
                serves = .service
                originDraft = ForwardDraft(origin: saved)
                // The tunnel failed on its port: the field is open, to choose another one.
                changingPort = model.tunnels.first { $0.spec.id == editing.id }?.originPortTaken ?? false
            }
            nameTyped = true
        }
        // The name follows the Service chosen until it is typed.
        .onChange(of: forward.name) { _, value in
            if isForward && !nameTyped { name = value }
        }
        .onChange(of: originDraft.name) { _, value in
            if usesService && !nameTyped { name = value }
        }
        .task { if editing == nil { await model.detect() } }
        .task(id: runsInCluster) { if runsInCluster { await loadContexts() } }
        .task(id: context) { if runsInCluster { await loadNamespaces() } }
        .confirmationDialog(L("form.dirty.title"), isPresented: $askDiscard, titleVisibility: .visible) {
            Button(L("form.dirty.discard"), role: .destructive) { done(nil) }
            Button(L("form.dirty.keep"), role: .cancel) {}
        }
    }

    private var title: String {
        switch (editing == nil, isForward) {
        case (true, false): L("form.titleNew")
        case (false, false): L("form.titleEdit")
        case (true, true): L("form.titleNewForward")
        case (false, true): L("form.titleEditForward")
        }
    }

    private var saveTitle: String {
        if editing != nil { return L("form.save") }
        return isForward ? L("form.createForward") : L("form.create")
    }

    /// The name field, remembering that it was typed.
    private var typedName: Binding<String> {
        Binding(get: { name }, set: { name = $0; nameTyped = true })
    }

    private var kindHelp: String {
        switch kind {
        case .managed: L("form.kindHelp.managed")
        case .named: ""
        case .quick: L("form.kindHelp.quick")
        case .forward: L("form.kindHelp.forward")
        }
    }

    @ViewBuilder private var fields: some View {
        switch kind {
        case .managed:
            TextField(L("form.hostname"), text: $hostname, prompt: Text(L("form.hostname.prompt"))).disabled(lockedIdentity)
            servesPicker
            if usesService {
                serviceFields
                NoteLabel(text: L("form.origin.noCluster"), systemImage: "info.circle", tint: .secondary)
                savedPortField
            } else {
                Picker(L("form.runsWhere"), selection: $inCluster) {
                    Text(L("form.runsMac")).tag(false)
                    Text(L("form.runsCluster")).tag(true)
                }
                .pickerStyle(.segmented).disabled(lockedIdentity)
                if inCluster { clusterFields }
                TextField(
                    inCluster ? L("form.targetCluster") : L("form.targetQuick"), text: $target,
                    prompt: Text(inCluster ? L("form.targetCluster.prompt") : L("form.targetQuick.prompt")))
                if inCluster { Text(L("form.clusterHelp")).font(.subheadline).foregroundStyle(.secondary) }
            }
            TextField(L("form.accessMails"), text: $mails, prompt: Text(L("form.accessMails.prompt"))).disabled(isPublic)
            Toggle(L("form.public"), isOn: $isPublic)
            if isPublic {
                NoteLabel(text: L("form.publicWarning"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
            } else {
                Text(L("form.accessHelp")).font(.subheadline).foregroundStyle(.secondary)
            }
            if !managedReady {
                NoteLabel(text: L("form.managedNeedsToken"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                Button(L("form.openSettings"), action: openSettings)
            }
        case .quick:
            // Without e-mails the address is open to anyone who has it.
            if mails.split(separator: ",").allSatisfy({ $0.trimmingCharacters(in: .whitespaces).isEmpty }) {
                NoteLabel(text: L("form.quickWarning"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
            }
            servesPicker
            if usesService {
                serviceFields
            } else {
                TextField(L("form.targetQuick"), text: $target, prompt: Text(L("form.targetQuick.prompt")))
            }
            TextField(L("form.mails"), text: $mails, prompt: Text(L("form.accessMails.prompt")))
            Text(L("form.mailsHelp")).font(.subheadline).foregroundStyle(.secondary)
        case .named where legacyNamed:
            TextField(L("form.targetNamed"), text: $target)
            Text(L("form.namedHelp")).font(.subheadline).foregroundStyle(.secondary)
        case .named:
            TextField(L("form.hostname"), text: $hostname, prompt: Text(L("form.hostname.prompt"))).disabled(lockedIdentity)
            TextField(L("form.targetQuick"), text: $target, prompt: Text(L("form.targetQuick.prompt")))
            NoteLabel(text: L("form.drivenHelp"), systemImage: "exclamationmark.triangle.fill", tint: .orange)
            if !model.cli.installed {
                NoteLabel(text: L("form.drivenNeedsCloudflared"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                Button(L("form.openSettings"), action: openSettings)
            }
        case .forward:
            ForwardFields(model: model, draft: $forward, sharedWith: model.forwardSharing(port: forward.local, except: editing?.id))
        }
    }

    /// Where the tunnel sends what it receives: a local address, or a Service of a cluster.
    private var servesPicker: some View {
        Picker(L("form.origin"), selection: $serves) {
            Text(L("form.origin.address")).tag(Served.address)
            Text(L("form.origin.service")).tag(Served.service)
        }
        .pickerStyle(.segmented)
    }

    /// The cluster pickers of the Forward form, without the local port: the core picks it.
    @ViewBuilder private var serviceFields: some View {
        ForwardFields(model: model, draft: $originDraft, sharedWith: nil, asksLocalPort: false)
        Text(L("form.origin.help")).font(.subheadline).foregroundStyle(.secondary)
    }

    /// A Managed tunnel keeps one port on this Mac: Cloudflare stores the address that points to it.
    /// It is never asked for when the tunnel is created.
    @ViewBuilder private var savedPortField: some View {
        if kind == .managed && savedPort != 0 {
            LabeledContent(L("form.origin.localPort")) {
                if changingPort {
                    TextField("", text: $originDraft.localPort, prompt: Text(L("form.origin.portAuto")))
                        .labelsHidden().multilineTextAlignment(.trailing).frame(width: 90)
                } else {
                    HStack(spacing: 8) {
                        Text(originDraft.localPort).monospacedDigit().foregroundStyle(.secondary).textSelection(.enabled)
                        Button(L("form.origin.changePort")) { changingPort = true }.controlSize(.small)
                    }
                }
            }
            .probingPort(originDraft.stored, busy: $savedPortBusy)
            if savedPortBusy {
                NoteLabel(
                    text: L("form.origin.portBusy", String(originDraft.stored)), systemImage: "exclamationmark.triangle.fill", tint: .orange)
            } else {
                Text(L("form.origin.portHelp")).font(.subheadline).foregroundStyle(.secondary)
            }
        }
    }

    /// Always visible: the reason the form cannot be saved, the error of the last attempt, and
    /// the buttons.
    private var footer: some View {
        VStack(alignment: .leading, spacing: 6) {
            Divider()
            if let error {
                NoteLabel(text: error, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                    .textSelection(.enabled).padding(.horizontal, 16)
            } else if let problem {
                NoteLabel(text: problem, systemImage: "info.circle", tint: .secondary).padding(.horizontal, 16)
            }
            HStack {
                if busy {
                    ProgressView().controlSize(.small)
                    Text(editing == nil && kind == .managed ? L("form.creating") : L("form.saving")).font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button(L("form.cancel")) { isDirty ? (askDiscard = true) : done(nil) }
                    .keyboardShortcut(.cancelAction).disabled(busy)
                Button(saveTitle, action: save)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!canSave)
            }
            .padding(.horizontal, 16).padding(.bottom, 10)
        }
        .background(.bar)
    }

    private func save() {
        let spec = draft
        busy = true
        error = nil
        Task {
            do {
                try await model.save(spec)
                done(spec.id)
            } catch {
                self.error = describe(error)
            }
            busy = false
        }
    }

    /// The timeout of this tunnel alone; "default" follows Settings.
    private var idlePicker: some View {
        let choices = Array(Set(idleChoices() + (idleChoice.map { [$0] } ?? []))).sorted()
        return VStack(alignment: .leading, spacing: 4) {
            Picker(L("form.idle"), selection: $idleChoice) {
                Text(L("form.idleDefault", model.idleMinutes == 0 ? L("settings.idleNever") : L("form.idleMinutes", String(model.idleMinutes))))
                    .tag(UInt32?.none)
                ForEach(choices, id: \.self) { minutes in
                    Text(minutes == 0 ? L("settings.idleNever") : L("form.idleMinutes", String(minutes))).tag(UInt32?.some(minutes))
                }
            }
            Text(L("form.idleHelp")).font(.subheadline).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private var clusterFields: some View {
        if !model.kubectlInstalled {
            NoteLabel(text: L("form.kubectlMissing"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
        } else {
            Picker(L("form.context"), selection: $context) {
                Text(L("form.contextCurrent")).tag("")
                ForEach(contexts, id: \.self) { Text($0).tag($0) }
            }
            .disabled(lockedIdentity)
            if namespaces.isEmpty {
                TextField(L("form.namespace"), text: $namespace).disabled(lockedIdentity)
            } else {
                Picker(L("form.namespace"), selection: $namespace) {
                    if namespace.isEmpty { Text("—").tag("") }
                    ForEach(namespaces, id: \.self) { Text($0).tag($0) }
                }
                .disabled(lockedIdentity)
            }
            if let clusterError { NoteLabel(text: clusterError, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary) }
        }
    }

    private func loadContexts() async {
        contexts = await model.kubeContexts()
    }

    private func loadNamespaces() async {
        clusterError = nil
        do {
            namespaces = try await model.kubeNamespaces(context: context)
        } catch {
            namespaces = []
            clusterError = describe(error)
        }
    }

    /// What was found running locally: one click fills the name, the subdomain and the address.
    @ViewBuilder private var detectedList: some View {
        Section {
            VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(L("detect.title")).font(.subheadline).foregroundStyle(.secondary)
                if model.detecting { ProgressView().controlSize(.mini) }
                Spacer()
                IconButton(title: L("detect.refresh"), systemImage: "arrow.clockwise") { Task { await model.detect() } }
                    .disabled(model.detecting)
            }
            if model.detected.isEmpty && !model.detecting {
                Text(L("detect.none")).font(.subheadline).foregroundStyle(.secondary)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(model.detected.enumerated()), id: \.offset) { _, found in
                        Button { fill(found) } label: {
                            HStack(spacing: 8) {
                                Image(systemName: found.source == .kubernetes ? "shippingbox" : "cube")
                                    .foregroundStyle(.secondary)
                                VStack(alignment: .leading, spacing: 0) {
                                    Text(found.name).fontWeight(.medium)
                                    Text(detail(found)).font(.subheadline).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if found.taken {
                                    Text(L("detect.taken")).font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .padding(.vertical, 2)
                    }
                }
            }
            .frame(maxHeight: 150)
            if !model.detected.isEmpty { Text(L("detect.help")).font(.subheadline).foregroundStyle(.secondary) }
        }
        }
    }

    private func detail(_ found: ServiceView) -> String {
        let place: String
        switch found.source {
        case .compose: place = L("detect.compose", found.group)
        case .docker: place = L("detect.docker")
        case .kubernetes: place = L("detect.kubernetes", found.namespace)
        }
        return "\(place) · \(found.target)" + (found.hostname.isEmpty ? "" : " → \(found.hostname)")
    }

    private func fill(_ found: ServiceView) {
        kind = .managed
        serves = .address
        name = found.name
        hostname = found.hostname
        target = found.target
        inCluster = found.source == .kubernetes
        context = found.context
        namespace = found.namespace
    }
}
