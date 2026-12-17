import SwiftUI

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

    // MARK: Validation (what the core would refuse anyway, said before the round trip)

    private var trimmedName: String { name.trimmingCharacters(in: .whitespaces) }
    private var trimmedTarget: String { target.trimmingCharacters(in: .whitespaces) }
    private var trimmedHostname: String { hostname.trimmingCharacters(in: .whitespaces).lowercased() }

    /// The spec as typed, untrimmed: the core normalizes it and says what is missing.
    private var draft: SpecView {
        SpecView(
            id: editing?.id ?? newId, name: name, kind: kind, target: isForward ? "" : target,
            allowedMail: isForward ? [] : mails.split(separator: ",").map(String.init), hostname: isForward ? "" : hostname,
            accountId: editing?.accountId ?? "", tunnelId: editing?.tunnelId ?? "", zoneId: editing?.zoneId ?? "",
            dnsRecordId: editing?.dnsRecordId ?? "", accessAppId: editing?.accessAppId ?? "",
            public: !isForward && isPublic,
            k8sContext: isForward ? forward.context : inCluster ? context : "",
            k8sNamespace: isForward ? forward.namespace : inCluster ? namespace : "",
            forwardResourceKind: isForward ? forward.kind : .service,
            forwardResourceName: isForward ? forward.name : "",
            forwardRemotePort: isForward ? forward.remote : 0, forwardLocalPort: isForward ? forward.local : 0,
            origin: isForward ? nil : editing?.origin,
            configPath: editing?.configPath ?? "", idleMinutes: idleChoice)
    }

    /// The first thing that stops the form from being saved, in words; nil when it can be.
    /// The rules are the core's (`specProblem`); only the namespace toggle is the form's own.
    private var problem: String? {
        switch specProblem(spec: draft, creating: editing == nil) {
        case .name: return L("form.invalid.name")
        case .target: return isForward ? L("form.invalid.forwardTarget") : L("form.invalid.target")
        case .context: return L("form.invalid.context")
        case .namespace: return L("form.invalid.namespace")
        case .port: return L("form.invalid.port")
        case .hostname: return L("form.invalid.hostname")
        case .mails: return L("form.invalid.mails")
        case nil: break
        }
        if kind == .managed && inCluster && namespace.isEmpty { return L("form.invalid.namespace") }
        return nil
    }

    /// Something was typed or changed: leaving would lose it.
    private var isDirty: Bool {
        if isForward {
            // The context and namespace are filled in by themselves: only a choice of the user counts.
            guard let editing else { return !(trimmedName.isEmpty && forward.name.isEmpty && forward.remotePort.isEmpty && forward.localPort.isEmpty) }
            return trimmedName != editing.name || forward != ForwardDraft(editing) || idleChoice != editing.idleMinutes
        }
        guard let editing else { return !(trimmedName.isEmpty && trimmedTarget.isEmpty && trimmedHostname.isEmpty && mails.isEmpty) }
        return trimmedName != editing.name || trimmedTarget != editing.target || trimmedHostname != editing.hostname
            || mails.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                != editing.allowedMail
            || isPublic != editing.public || idleChoice != editing.idleMinutes
    }

    private var canSave: Bool {
        if busy || !model.coreReady || problem != nil { return false }
        if kind == .managed && (!managedReady || (inCluster && !model.kubectlInstalled)) { return false }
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
            nameTyped = true
        }
        // The name follows the Service chosen until it is typed.
        .onChange(of: forward.name) { _, value in
            if isForward && !nameTyped { name = value }
        }
        .task { if editing == nil { await model.detect() } }
        .task(id: inCluster) { if inCluster { await loadContexts() } }
        .task(id: context) { if inCluster { await loadNamespaces() } }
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
            TextField(L("form.accessMails"), text: $mails, prompt: Text(L("form.accessMails.prompt"))).disabled(isPublic)
            Toggle(L("form.public"), isOn: $isPublic)
            if isPublic {
                NoteLabel(text: L("form.publicWarning"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
            } else {
                Text(L("form.accessHelp")).font(.subheadline).foregroundStyle(.secondary)
            }
            if !managedReady {
                NoteLabel(text: L("form.managedNeedsToken"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
                Button(L("form.openSettings"), action: openSettings)
            }
        case .quick:
            TextField(L("form.targetQuick"), text: $target, prompt: Text(L("form.targetQuick.prompt")))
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
                NoteLabel(text: L("form.drivenNeedsCloudflared"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
                Button(L("form.openSettings"), action: openSettings)
            }
        case .forward:
            ForwardFields(model: model, draft: $forward, sharedWith: model.forwardSharing(port: forward.local, except: editing?.id))
        }
    }

    /// Always visible: the reason the form cannot be saved, the error of the last attempt, and
    /// the buttons.
    private var footer: some View {
        VStack(alignment: .leading, spacing: 6) {
            Divider()
            if let error {
                NoteLabel(text: error, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
                    .textSelection(.enabled).padding(.horizontal, 16)
            } else if isDirty, let problem {
                NoteLabel(text: problem, systemImage: "info.circle", tint: .secondary).padding(.horizontal, 16)
            }
            HStack {
                if busy {
                    ProgressView().controlSize(.small)
                    Text(isForward ? L("form.saving") : L("form.creating")).font(.subheadline).foregroundStyle(.secondary)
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
            NoteLabel(text: L("form.kubectlMissing"), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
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
            if let clusterError { NoteLabel(text: clusterError, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red) }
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
                Button { Task { await model.detect() } } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.borderless).help(L("detect.refresh")).disabled(model.detecting)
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
        name = found.name
        hostname = found.hostname
        target = found.target
        inCluster = found.source == .kubernetes
        context = found.context
        namespace = found.namespace
    }
}
