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
    // Nothing calls the Forward lists yet: issue #11 translates the reason and shows it in the form.
    case .Cluster(let reason): return L("error.kube", String(describing: reason))
    case .ClusterApi(let detail): return L("error.kube", detail)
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
