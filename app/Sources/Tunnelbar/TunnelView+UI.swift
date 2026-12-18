import SwiftUI

/// What the panel row and the window detail both show for a Tunnel.
extension TunnelView {
    var active: Bool { state == .running || state == .starting }

    var color: Color {
        switch state {
        case .idle: .gray
        case .starting: .yellow
        case .running: .green
        case .failed: .red
        }
    }

    /// The state in words, then what it is about: never the color alone.
    var subtitle: String {
        switch state {
        case .failed(let detail): return L("state.failedDetail", detail)
        case .starting: return L("state.starting")
        case .running: return L("state.line", L("state.running"), url ?? spec.target)
        case .idle: return L("state.line", L("state.idle"), target)
        }
    }

    private var target: String {
        switch spec.kind {
        case .quick: return L("kind.quickTarget", spec.target)
        case .named where spec.drivenNamed: return L("kind.managedTarget", spec.hostname, spec.target)
        case .named: return L("kind.namedTarget", spec.target)
        case .managed: return L("kind.managedTarget", spec.hostname, spec.target)
        }
    }

    var subtitleColor: Color {
        if case .failed = state { .primary } else { .secondary }
    }
}

extension HealthView {
    var color: Color {
        switch self {
        case .healthy: .green
        case .degraded: .orange
        case .down: .red
        case .inactive, .unknown: .gray
        }
    }
}

/// One place a Tunnel lives: an icon, its color, and what it means in words.
struct Place {
    let symbol: String
    let color: Color
    let text: String
}

/// Where a Tunnel lives: a laptop when it is saved on this Mac (colored by what its process is
/// doing), a pod when it runs in a cluster, a cloud when it exists in the Cloudflare account
/// (colored by the health Cloudflare reports). A Quick Tunnel only has the laptop and a timer; an
/// account Tunnel this app does not know only has the cloud.
func places(local: TunnelView?, cloud: RemoteTunnelView?) -> [Place] {
    var found: [Place] = []
    if let local {
        found.append(
            local.spec.inCluster
                ? Place(symbol: "shippingbox", color: local.color, text: L("badge.cluster"))
                : Place(symbol: "laptopcomputer", color: local.color, text: L("badge.local")))
    }
    if cloud != nil || (local?.spec.remoteBacked ?? false) {
        // A stopped tunnel is "down" for Cloudflare: that is normal, not an alarm.
        let expectedDown = cloud?.health == .down && !(local?.active ?? true)
        found.append(
            Place(
                symbol: "cloud.fill", color: expectedDown ? .gray : (cloud?.health.color ?? .gray),
                text: cloud.map { L("badge.cloudHealth", $0.health.text) } ?? L("badge.cloud")))
    } else if local?.spec.kind == .quick {
        found.append(Place(symbol: "timer", color: .secondary, text: L("badge.quick")))
    }
    return found
}

struct LocationBadges: View {
    let local: TunnelView?
    let cloud: RemoteTunnelView?

    var body: some View {
        HStack(spacing: 4) {
            ForEach(places(local: local, cloud: cloud), id: \.symbol) { place in
                Image(systemName: place.symbol).foregroundStyle(place.color)
                    .help(place.text).accessibilityLabel(place.text)
            }
        }
        .font(.subheadline)
    }
}

/// What the Cloudflare side of the list is doing, when it has something to say.
/// `errorsOnly`: the panel only needs to hear about what went wrong.
struct CloudStatus: View {
    let model: TunnelbarModel
    var errorsOnly = false

    var body: some View {
        switch model.remoteState {
        case .notConfigured:
            if !errorsOnly { Text(L("remote.noToken")).font(.subheadline).foregroundStyle(.secondary) }
        case .loading: if !errorsOnly { ProgressView().controlSize(.mini) }
        case .failed(let detail):
            NoteLabel(text: detail, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                .textSelection(.enabled)
        case .viaCli: if !errorsOnly { Text(L("remote.viaCli")).font(.subheadline).foregroundStyle(.secondary) }
        case .loaded: EmptyView()
        }
    }
}

/// Routes of an account Tunnel, loaded on demand.
struct RoutesView: View {
    let model: TunnelbarModel
    let cloud: RemoteTunnelView

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if !cloud.remotelyManaged {
                Text(L("remote.localConfig")).font(.subheadline).foregroundStyle(.secondary)
            } else if let routes = model.routes[cloud.id] {
                if routes.isEmpty { Text(L("remote.noRoutes")).font(.subheadline).foregroundStyle(.secondary) }
                ForEach(Array(routes.enumerated()), id: \.offset) { _, route in
                    Text("\(route.hostname.isEmpty ? "*" : route.hostname) → \(route.service)")
                        .font(.subheadline).textSelection(.enabled)
                }
            } else {
                ProgressView().controlSize(.mini)
            }
        }
        .onAppear { if cloud.remotelyManaged { model.loadRoutes(cloud.id) } }
    }
}

/// What the location icons mean.
struct Legend: View {
    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 2) {
            GridRow {
                Label(L("legend.local"), systemImage: "laptopcomputer")
                Label(L("legend.cloud"), systemImage: "cloud.fill")
            }
            GridRow {
                Label(L("legend.cluster"), systemImage: "shippingbox")
                Label(L("legend.quick"), systemImage: "timer")
            }
        }
        .font(.subheadline).foregroundStyle(.secondary)
    }
}

/// The last lines a tunnel's process wrote, opened on the newest one.
struct LogView: View {
    let lines: [String]

    var body: some View {
        ScrollView {
            Text(lines.isEmpty ? L("row.noLogs") : lines.suffix(200).joined(separator: "\n"))
                .font(.system(.subheadline, design: .monospaced)).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .defaultScrollAnchor(.bottom)
        .padding(6).background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
    }
}

/// The log with its title and a way to copy it.
struct LogSection: View {
    let model: TunnelbarModel
    let lines: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(L("row.logs")).font(.subheadline).foregroundStyle(.secondary)
                Spacer()
                Button(L("row.copyLogs")) { model.copy(lines.joined(separator: "\n"), notice: L("notice.logCopied")) }
                    .buttonStyle(.borderless).font(.subheadline).disabled(lines.isEmpty)
            }
            LogView(lines: lines).frame(height: 240)
        }
    }
}

/// A button that is only an icon: still has a name for VoiceOver and a tooltip, and a target
/// big enough to hit.
struct IconButton: View {
    let title: String
    let systemImage: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage).frame(width: 24, height: 24).contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .help(title)
        .accessibilityLabel(title)
    }
}

/// An icon whose shape (not only its color) tells the state.
struct StateGlyph: View {
    let local: TunnelView?
    let cloud: RemoteTunnelView?
    var pending: Pending?

    var body: some View {
        Group {
            if pending != nil {
                ProgressView().controlSize(.mini)
            } else if let local {
                switch local.state {
                case .idle: Image(systemName: "circle").foregroundStyle(.secondary)
                case .starting: ProgressView().controlSize(.mini)
                case .running: Image(systemName: "circle.fill").foregroundStyle(.green)
                case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red)
                }
            } else if let cloud {
                switch cloud.health {
                case .healthy: Image(systemName: "circle.fill").foregroundStyle(.green)
                case .degraded: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                case .down: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red)
                case .inactive, .unknown: Image(systemName: "circle").foregroundStyle(.secondary)
                }
            }
        }
        .frame(width: 16, height: 16)
        .accessibilityHidden(true)
    }
}

extension TunnelEntry {
    /// The line under the name: state in words, then what it is about.
    var stateLine: String {
        if let pending { return pending.text }
        if let local { return local.subtitle }
        return cloud?.health.text ?? ""
    }

    /// What VoiceOver reads for the whole row.
    var spokenLabel: String {
        ([L("a11y.row", name, stateLine)] + places(local: local, cloud: cloud).map(\.text)).joined(separator: ", ")
    }
}

/// One tunnel in the list: state, name, places, and the state in words.
struct EntryRow: View {
    let entry: TunnelEntry

    var body: some View {
        HStack(spacing: 8) {
            StateGlyph(local: entry.local, cloud: entry.cloud, pending: entry.pending)
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 6) {
                    Text(entry.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                    LocationBadges(local: entry.local, cloud: entry.cloud).layoutPriority(1)
                }
                Text(entry.stateLine).font(.subheadline)
                    .foregroundStyle(entry.local?.subtitleColor ?? .secondary)
                    .lineLimit(1).truncationMode(.middle)
            }
        }
        .help(entry.name + "\n" + entry.stateLine)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(entry.spokenLabel)
    }
}

/// A message above the content. An error has an icon of its own and a way to close it.
struct Banner: View {
    let text: String
    let isError: Bool
    var dismiss: (() -> Void)?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: isError ? "exclamationmark.triangle.fill" : "info.circle")
                .foregroundStyle(isError ? .red : .secondary)
            Text(text).font(.subheadline).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            if let dismiss {
                IconButton(title: L("notice.dismiss"), systemImage: "xmark", action: dismiss)
            }
        }
        .padding(8)
        .background(.quaternary)
        .accessibilityElement(children: .contain)
    }
}

/// A note with a colored icon and readable text.
struct NoteLabel: View {
    let text: String
    let systemImage: String
    let tint: Color
    var textColor: Color = .secondary

    var body: some View {
        Label {
            Text(text).foregroundStyle(textColor)
        } icon: {
            Image(systemName: systemImage).foregroundStyle(tint)
        }
        .font(.subheadline)
    }
}
