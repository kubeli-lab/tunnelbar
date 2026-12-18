import SwiftUI

/// The compact menu bar panel: every saved tunnel with a switch to turn it on or off, the ones
/// that run (or failed) first, and a shortcut to copy the address. Anything else (the account's
/// other tunnels, add, edit, delete, logs, settings) happens in the window, which the panel opens.
struct PanelView: View {
    let model: TunnelbarModel
    @Environment(\.openWindow) private var openWindow
    @State private var contentHeight: CGFloat = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Divider()
            if let error = model.startError { Banner(text: L("banner.coreFailed", error), isError: true) }
            if let notice = model.notice {
                Banner(text: notice.text, isError: notice.isError, dismiss: { model.dismissNotice() })
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    if model.cloudflaredPath == nil {
                        Text(L("panel.noCloudflared")).font(.callout)
                        Button(L("form.openSettings")) { open(.settings) }
                    }
                    if model.panelEntries.isEmpty {
                        Text(L("panel.noTunnels")).font(.callout).foregroundStyle(.secondary)
                    }
                    ForEach(model.panelEntries) { entry in
                        PanelRow(model: model, entry: entry, open: { open(.tunnel(entry.id)) })
                    }
                    CloudStatus(model: model, errorsOnly: true)
                }
                .padding(12)
                .background(
                    GeometryReader { proxy in Color.clear.preference(key: ContentHeight.self, value: proxy.size.height) }
                )
            }
            // A scroll view alone collapses to nothing in the menu bar window: give it the height
            // of its content, up to a limit.
            .frame(height: min(max(contentHeight, 44), 420))
            .onPreferenceChange(ContentHeight.self) { contentHeight = $0 }
            Divider()
            footer
        }
        .frame(width: 380)
    }

    private func open(_ target: WindowTarget?) {
        model.windowTarget = target
        openWindow(id: "main")
        NSApp.activate(ignoringOtherApps: true)
    }

    private var header: some View {
        HStack {
            Text(L("panel.title")).font(.headline)
            Spacer()
            if model.hasRemoteSource {
                IconButton(title: L("remote.refresh"), systemImage: "arrow.clockwise") { model.refreshRemote() }
            }
        }
        .padding(12)
    }

    private var footer: some View {
        HStack {
            Button { open(nil) } label: { Label(L("panel.openWindow"), systemImage: "macwindow") }
                .buttonStyle(.borderless)
            IconButton(title: L("settings.title"), systemImage: "gearshape") { open(.settings) }
            Spacer()
            Button(model.quitStopsTunnels ? L("panel.quitStop") : L("panel.quit")) { model.quit() }
                .buttonStyle(.borderless).foregroundStyle(.secondary)
        }
        .padding(10)
    }
}

private struct ContentHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

/// One tunnel in the panel. The name opens it in the window; the switch and the address shortcut
/// stay here because they are what one reaches for in the menu bar.
private struct PanelRow: View {
    let model: TunnelbarModel
    let entry: TunnelEntry
    let open: () -> Void

    var body: some View {
        HStack(spacing: 4) {
            Button(action: open) {
                EntryRow(entry: entry)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if let tunnel = entry.local {
                // A Forward's address is fixed: the button is there whether it runs or not.
                if let address = tunnel.address {
                    IconButton(title: L("row.copyUrl"), systemImage: "doc.on.doc") { model.copy(address) }
                }
                Toggle(
                    tunnel.spec.name,
                    isOn: Binding(
                        get: { tunnel.switchedOn || entry.pending == .starting },
                        set: { $0 ? model.start(tunnel.spec.id) : model.stop(tunnel.spec.id) })
                )
                .toggleStyle(.switch)
                .labelsHidden()
                .disabled(entry.pending != nil)
                .help(tunnel.switchedOn ? L("row.stop") : L("row.start"))
            }
        }
    }
}
