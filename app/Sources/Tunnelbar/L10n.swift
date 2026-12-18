import Foundation

/// Text translated into the machine's language (`app/Resources/<language>.lproj/Localizable.strings`).
/// Keys are checked by `scripts/check-l10n.py`: a missing or unused key fails the build.
/// Arguments replace `%1$@`, `%2$@`…: always pass `String`s.
// swift-format-ignore: AlwaysUseLowerCamelCase
// One letter on purpose: it wraps every string shown to the user.
func L(_ key: String, _ args: String...) -> String {
    let format = Bundle.main.localizedString(forKey: key, value: nil, table: nil)
    return args.isEmpty ? format : String(format: format, arguments: args)
}

/// Readable message for a core error.
func describe(_ error: Error) -> String {
    guard let error = error as? TunnelbarError else { return error.localizedDescription }
    switch error {
    case .NotInstalled: return L("error.notInstalled")
    case .AlreadyRunning: return L("error.alreadyRunning")
    case .UnknownTunnel: return L("error.unknownTunnel")
    case .InvalidSpec(let detail): return L("error.invalidSpec", detail)
    case .ConfigFile(let detail): return L("error.configFile", detail)
    case .Import(let detail): return L("error.import", detail)
    case .StartFailed(let detail): return L("error.startFailed", detail)
    case .NotLoggedIn: return L("error.notLoggedIn")
    case .Cli(let detail): return L("error.cli", detail)
    case .NoToken: return L("error.noToken")
    case .NotProtected: return L("error.notProtected")
    case .KubectlMissing: return L("error.kubectlMissing")
    case .Kube(let detail): return L("error.kube", detail)
    case .NoAccount: return L("error.noAccount")
    case .Unauthorized(_, _, let reason) where reason.contains("access.api.error.not_enabled"):
        return L("error.accessNotEnabled")
    case .Unauthorized(let status, let needs, let reason):
        let base = needs.isEmpty ? L("error.unauthorized", String(status)) : L("error.unauthorizedNeeds", String(status), needs)
        return reason.isEmpty ? base : base + " " + L("error.cloudflareSays", reason)
    case .Cloudflare(let detail): return L("error.cloudflare", detail)
    case .Network(let detail): return L("error.network", detail)
    case .Install(let detail): return L("error.install", detail)
    case .Cluster(let reason): return L("error.cluster", reason.text)
    case .ClusterApi(let detail): return L("error.clusterApi", detail)
    }
}

/// Why a Forward reconnects or failed, in words. Exhaustive on purpose: a cause added to the core
/// does not compile until it has a message here. `detail` is what the cluster or the system said,
/// in its own words.
extension ReasonView {
    var text: String {
        switch self {
        case .connectingToCluster: L("reason.connectingToCluster")
        case .searchingPod: L("reason.searchingPod")
        case .noReadyPod: L("reason.noReadyPod")
        case .podNotReady(let pod): L("reason.podNotReady", pod)
        case .apiUnreachable(let detail): L("reason.apiUnreachable", detail)
        case .apiError(let code, let detail): L("reason.apiError", String(code), detail)
        case .portInUse(let port): L("reason.portInUse", String(port))
        case .portUnavailable(let port, let detail): L("reason.portUnavailable", String(port), detail)
        case .authFailed(let detail): L("reason.authFailed", detail)
        case .accessDenied(let detail): L("reason.accessDenied", detail)
        case .notFound(let detail): L("reason.notFound", detail)
        case .serviceNotFound(let namespace, let service): L("reason.serviceNotFound", namespace, service)
        case .externalNameService: L("reason.externalNameService")
        case .serviceWithoutSelector: L("reason.serviceWithoutSelector")
        case .portNotExposed(let port): L("reason.portNotExposed", String(port))
        case .invalidTargetPort(let value): L("reason.invalidTargetPort", String(value))
        case .contextMissing(let context): L("reason.contextMissing", context)
        case .kubeconfig(let detail): L("reason.kubeconfig", detail)
        }
    }
}

extension HealthView {
    var text: String {
        switch self {
        case .healthy: L("health.healthy")
        case .degraded: L("health.degraded")
        case .down: L("health.down")
        case .inactive: L("health.inactive")
        case .unknown: L("health.unknown")
        }
    }
}

/// What a spec is, as the core decides it (one call per read: the rules are not copied here).
extension SpecView {
    private var facts: SpecFacts { specFacts(spec: self) }

    /// A Named tunnel the app created itself (it has an id and a config file).
    var drivenNamed: Bool { facts.driven }
    /// Exists in the Cloudflare account because of this app: deleting it there is part of deleting it here.
    var remoteBacked: Bool { facts.remoteBacked }
    /// `cloudflared` runs as a Deployment in a Kubernetes namespace, not on this Mac.
    var inCluster: Bool { facts.inCluster }
    /// A Managed tunnel with an Access application in front of its hostname.
    var protectedByAccess: Bool { facts.protected }
    /// A Managed tunnel that would answer anyone, and was not made public on purpose: it will not start.
    var unprotected: Bool { facts.unprotected }
}
