import Darwin
import SwiftUI

/// What the Forward form edits, as typed: the ports stay text until the form is saved, and a
/// local port left empty follows the remote one.
struct ForwardDraft: Equatable {
    var context = ""
    var namespace = ""
    var kind: ResourceKindView = .service
    var name = ""
    var remotePort = ""
    var localPort = ""

    init() {}

    /// The saved values, kept as they are.
    init(_ spec: SpecView) {
        context = spec.k8sContext
        namespace = spec.k8sNamespace
        kind = spec.forwardResourceKind
        name = spec.forwardResourceName
        remotePort = spec.forwardRemotePort == 0 ? "" : String(spec.forwardRemotePort)
        localPort = spec.forwardLocalPort == spec.forwardRemotePort ? "" : String(spec.forwardLocalPort)
    }

    /// The cluster side of a tunnel's origin. Its local port is the one saved with a Managed tunnel,
    /// empty when the core has not chosen one yet.
    init(origin: ClusterOriginView) {
        context = origin.context
        namespace = origin.namespace
        kind = origin.resourceKind
        name = origin.resourceName
        remotePort = origin.port == 0 ? "" : String(origin.port)
        localPort = origin.localPort == 0 ? "" : String(origin.localPort)
    }

    /// 0 when empty or not a port: the core says what is wrong.
    var remote: UInt16 { UInt16(remotePort.trimmingCharacters(in: .whitespaces)) ?? 0 }
    var local: UInt16 {
        let typed = localPort.trimmingCharacters(in: .whitespaces)
        return typed.isEmpty ? remote : UInt16(typed) ?? 0
    }
    /// The local port of an origin: 0 when empty or not a port, and the core then picks one.
    var stored: UInt16 { UInt16(localPort.trimmingCharacters(in: .whitespaces)) ?? 0 }
}

/// One list read from the cluster: while it is read, what it holds, or why it could not be.
private enum Reading<Value> {
    case loading
    case loaded(Value)
    case failed(String)

    var value: Value? {
        if case .loaded(let value) = self { value } else { nil }
    }
}

/// The fields of a Forward, filled from the cluster: context, namespace, then a Service or a Pod
/// and its port. Each list is read off the main thread; when one cannot be read, the field is a
/// text field, so that a Forward can still be edited while the cluster is down.
struct ForwardFields: View {
    let model: TunnelbarModel
    @Binding var draft: ForwardDraft
    /// Another saved Forward that listens on the local port typed, if any.
    let sharedWith: String?
    /// A Forward asks for its local port here. The origin of a tunnel does not: the core picks it.
    var asksLocalPort = true

    @State private var contexts: Reading<[String]> = .loading
    @State private var namespaces: Reading<[String]>?
    @State private var targets: Reading<[TargetView]>?
    @State private var attempt = 0
    @State private var portBusy = false

    private struct Step: Hashable {
        var attempt: Int
        var context: String
        var namespace = ""
        var ready: Bool
    }

    private var local: UInt16 { draft.local }

    var body: some View {
        Group {
            contextField
            namespaceField
            targetField
            remotePortField
            if asksLocalPort {
                LabeledContent(L("form.forward.localPort")) {
                    TextField("", text: $draft.localPort, prompt: Text(draft.remotePort))
                        .labelsHidden().multilineTextAlignment(.trailing).frame(width: 90)
                }
                portHint
            }
            if let failure {
                HStack {
                    NoteLabel(text: failure, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .red)
                        .textSelection(.enabled)
                    Spacer(minLength: 8)
                    Button(L("form.forward.retry")) { attempt += 1 }.controlSize(.small)
                }
            }
        }
        .task(id: attempt) { await loadContexts() }
        .task(id: Step(attempt: attempt, context: draft.context, ready: contexts.value != nil)) { await loadNamespaces() }
        .task(
            id: Step(attempt: attempt, context: draft.context, namespace: draft.namespace, ready: namespaces?.value != nil)
        ) { await loadTargets() }
        .probingPort(asksLocalPort ? local : 0, busy: $portBusy)
    }

    // MARK: Fields

    @ViewBuilder private var contextField: some View {
        switch contexts {
        case .loading: waiting(L("form.context"))
        case .loaded(let list):
            Picker(L("form.context"), selection: contextBinding) {
                if draft.context.isEmpty { Text("—").tag("") }
                ForEach(including(draft.context, in: list), id: \.self) { Text($0).tag($0) }
            }
        case .failed:
            TextField(L("form.context"), text: contextBinding, prompt: Text(L("form.forward.typePrompt")))
        }
    }

    @ViewBuilder private var namespaceField: some View {
        switch namespaces {
        case nil:
            // The contexts could not be read: the cluster may be down, and a Forward can still be edited.
            if case .failed = contexts { TextField(L("form.namespace"), text: namespaceBinding, prompt: Text(L("form.forward.typePrompt"))) }
        case .loading: waiting(L("form.namespace"))
        case .loaded(let list):
            Picker(L("form.namespace"), selection: namespaceBinding) {
                if draft.namespace.isEmpty { Text("—").tag("") }
                ForEach(including(draft.namespace, in: list), id: \.self) { Text($0).tag($0) }
            }
        case .failed:
            TextField(L("form.namespace"), text: namespaceBinding, prompt: Text(L("form.forward.typePrompt")))
        }
    }

    @ViewBuilder private var targetField: some View {
        switch targets {
        case nil:
            if namespaces == nil, case .failed = contexts { typedTarget } else if case .failed? = namespaces { typedTarget }
        case .loading: waiting(L("form.forward.target"))
        case .loaded(let list) where !list.isEmpty:
            Picker(L("form.forward.target"), selection: targetBinding(list)) {
                if draft.name.isEmpty { Text(L("form.forward.targetChoose")).tag("") }
                let services = list.filter { $0.kind == .service }
                let pods = list.filter { $0.kind == .pod }
                if !services.isEmpty {
                    Section(L("form.forward.services")) { ForEach(services, id: \.name) { Text($0.name).tag(key($0.kind, $0.name)) } }
                }
                if !pods.isEmpty {
                    Section(L("form.forward.pods")) { ForEach(pods, id: \.name) { Text($0.name).tag(key($0.kind, $0.name)) } }
                }
                // A saved target the cluster no longer lists stays selectable: editing keeps it.
                if !draft.name.isEmpty && !list.contains(where: { $0.kind == draft.kind && $0.name == draft.name }) {
                    Text(draft.name).tag(key(draft.kind, draft.name))
                }
            }
        case .loaded, .failed:
            typedTarget
            if case .loaded = targets { Text(L("form.forward.noTarget")).font(.subheadline).foregroundStyle(.secondary) }
        }
    }

    /// Nothing to choose from: the kind and the name are typed.
    @ViewBuilder private var typedTarget: some View {
        Picker(L("form.forward.kind"), selection: $draft.kind) {
            Text(L("form.forward.service")).tag(ResourceKindView.service)
            Text(L("form.forward.pod")).tag(ResourceKindView.pod)
        }
        .pickerStyle(.segmented)
        TextField(L("form.forward.target"), text: $draft.name, prompt: Text(L("form.forward.typePrompt")))
    }

    private var remotePortField: some View {
        LabeledContent(L("form.forward.remotePort")) {
            HStack(spacing: 4) {
                TextField("", text: $draft.remotePort).labelsHidden().multilineTextAlignment(.trailing).frame(width: 90)
                if let ports = selected?.ports, !ports.isEmpty {
                    Menu {
                        ForEach(ports, id: \.port) { port in
                            Button(port.name.map { "\(port.port) (\($0))" } ?? String(port.port)) { draft.remotePort = String(port.port) }
                        }
                    } label: {
                        Image(systemName: "list.bullet")
                    }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help(L("form.forward.portsOf", draft.name))
                }
            }
        }
    }

    @ViewBuilder private var portHint: some View {
        if let sharedWith {
            NoteLabel(text: L("form.forward.portShared", sharedWith), systemImage: "exclamationmark.triangle.fill", tint: .orange)
        } else if portBusy {
            NoteLabel(text: L("form.forward.portBusy", String(local)), systemImage: "exclamationmark.triangle.fill", tint: .orange)
        } else {
            Text(local == 0 ? L("form.forward.localHelpAny") : L("form.forward.localHelp", String(local)))
                .font(.subheadline).foregroundStyle(.secondary)
        }
    }

    private func waiting(_ label: String) -> some View {
        LabeledContent(label) {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small)
                Text(L("form.forward.loading")).foregroundStyle(.secondary)
            }
        }
    }

    // MARK: Bindings: a choice resets what depends on it, a restored value does not

    private var contextBinding: Binding<String> {
        Binding(
            get: { draft.context },
            set: { value in
                guard value != draft.context else { return }
                draft.context = value
                draft.namespace = ""
                draft.name = ""
                draft.remotePort = ""
            })
    }

    private var namespaceBinding: Binding<String> {
        Binding(
            get: { draft.namespace },
            set: { value in
                guard value != draft.namespace else { return }
                draft.namespace = value
                draft.name = ""
                draft.remotePort = ""
            })
    }

    private func targetBinding(_ list: [TargetView]) -> Binding<String> {
        Binding(
            get: { draft.name.isEmpty ? "" : key(draft.kind, draft.name) },
            set: { chosen in
                guard let target = list.first(where: { key($0.kind, $0.name) == chosen }) else { return }
                draft.kind = target.kind
                draft.name = target.name
                draft.remotePort = target.ports.first.map { String($0.port) } ?? ""
            })
    }

    private func key(_ kind: ResourceKindView, _ name: String) -> String { (kind == .service ? "service/" : "pod/") + name }

    private func including(_ value: String, in list: [String]) -> [String] {
        value.isEmpty || list.contains(value) ? list : [value] + list
    }

    private var selected: TargetView? {
        targets?.value?.first { $0.kind == draft.kind && $0.name == draft.name }
    }

    /// The first list that could not be read, in words.
    private var failure: String? {
        if case .failed(let text) = contexts { return text }
        if case .failed(let text)? = namespaces { return text }
        if case .failed(let text)? = targets { return text }
        return nil
    }

    // MARK: Reading the cluster

    private func loadContexts() async {
        contexts = .loading
        do {
            let list = try await model.forwardContexts()
            contexts = .loaded(list)
            // Several clusters: the user chooses, a Forward must never reach the wrong one by default.
            if draft.context.isEmpty, list.count == 1 { draft.context = list[0] }
        } catch {
            contexts = .failed(describe(error))
        }
    }

    private func loadNamespaces() async {
        guard contexts.value != nil, !draft.context.isEmpty else {
            namespaces = nil
            return
        }
        namespaces = .loading
        targets = nil
        do {
            let list = try await model.forwardNamespaces(context: draft.context)
            guard !Task.isCancelled else { return }
            namespaces = .loaded(list)
            if draft.namespace.isEmpty { draft.namespace = list.contains("default") ? "default" : list.first ?? "" }
        } catch {
            if !Task.isCancelled { namespaces = .failed(describe(error)) }
        }
    }

    private func loadTargets() async {
        guard namespaces?.value != nil, !draft.namespace.isEmpty else {
            targets = nil
            return
        }
        targets = .loading
        do {
            let list = try await model.forwardTargets(context: draft.context, namespace: draft.namespace)
            if !Task.isCancelled { targets = .loaded(list) }
        } catch {
            if !Task.isCancelled { targets = .failed(describe(error)) }
        }
    }
}

extension View {
    /// Keeps `busy` true while something else listens on `127.0.0.1:port`: said before a start
    /// fails on it. A port of 0 is not probed.
    func probingPort(_ port: UInt16, busy: Binding<Bool>) -> some View {
        task(id: port) {
            busy.wrappedValue = false
            guard port != 0 else { return }
            try? await Task.sleep(for: .milliseconds(300))
            if Task.isCancelled { return }
            let taken = await Task.detached { LocalPort.inUse(port) }.value
            if !Task.isCancelled { busy.wrappedValue = taken }
        }
    }
}

enum LocalPort {
    /// Whether something already listens on `127.0.0.1:port`. Binding is enough to know: nothing
    /// is left open.
    static func inUse(_ port: UInt16) -> Bool {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { return false }
        defer { close(fd) }
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let result = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        return result != 0 && errno == EADDRINUSE
    }
}
