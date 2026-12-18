import SwiftUI

/// App configuration. The Cloudflare API token is asked for here, and only here.
struct SettingsView: View {
    let model: TunnelbarModel
    var done: (() -> Void)?

    @State private var token = ""
    @State private var path = ""
    @State private var launchAtLogin = false
    @FocusState private var pathFocused: Bool
    @State private var showPermissions = false
    @State private var confirmingTokenRemoval = false
    @State private var confirmingLogout = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(L("settings.title")).font(.headline)
            tokenSection
            if model.hasToken { accountSection }
            cloudflaredSection
            idleSection
            importSection
            loginSection
            Toggle(L("settings.login"), isOn: $launchAtLogin)
                .onChange(of: launchAtLogin) { _, value in model.launchAtLogin = value }
            if let done {
                HStack {
                    Spacer()
                    Button(L("settings.done")) {
                        model.setCloudflaredPath(path)
                        done()
                    }
                    .keyboardShortcut(.defaultAction)
                }
            }
        }
        .textFieldStyle(.roundedBorder)
        .padding(12)
        .onAppear {
            path = model.cloudflaredSetting
            launchAtLogin = model.launchAtLogin
        }
        .onDisappear { applyPath() }
        .confirmationDialog(L("settings.tokenRemoveTitle"), isPresented: $confirmingTokenRemoval, titleVisibility: .visible) {
            Button(L("settings.tokenRemove"), role: .destructive) { model.removeToken() }
            Button(L("form.cancel"), role: .cancel) {}
        } message: {
            Text(L("settings.tokenRemoveConfirm"))
        }
        .confirmationDialog(L("settings.cliLogoutTitle"), isPresented: $confirmingLogout, titleVisibility: .visible) {
            Button(L("settings.cliLogout"), role: .destructive) { model.logoutCli() }
            Button(L("form.cancel"), role: .cancel) {}
        } message: {
            Text(L("settings.cliLogoutConfirm"))
        }
    }

    private var tokenSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("settings.token")).font(.subheadline)
            if model.hasToken {
                HStack(alignment: .firstTextBaseline) {
                    tokenStatus
                    Spacer()
                    Button(L("settings.tokenRemove"), role: .destructive) { confirmingTokenRemoval = true }
                }
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    Button(L("settings.tokenCreate")) { model.openTokenPage() }
                    Text(L("settings.tokenManual")).font(.subheadline).foregroundStyle(.secondary)
                }
                HStack {
                    SecureField(L("settings.tokenField"), text: $token)
                        .onSubmit { save() }
                    Button(L("settings.tokenSave")) { save() }
                        .disabled(token.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                if model.cli.loggedIn {
                    NoteLabel(
                        text: L("settings.certSource", shortId(model.cli.accountId), shortId(model.cli.zoneId)),
                        systemImage: "key.horizontal", tint: .green)
                }
                Text(L("settings.tokenWhy")).font(.subheadline).foregroundStyle(.secondary)
                // Not a DisclosureGroup: there only the small arrow opens it, not its title.
                Button {
                    withAnimation(.easeOut(duration: 0.15)) { showPermissions.toggle() }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                            .rotationEffect(.degrees(showPermissions ? 90 : 0))
                        Text(L("settings.tokenPermissions")).font(.subheadline)
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(.isButton)
                .accessibilityValue(showPermissions ? L("a11y.expanded") : L("a11y.collapsed"))
                if showPermissions {
                    Text(L("settings.tokenHelp")).font(.subheadline).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    /// Does the saved token work? What the account list says right after it was used.
    @ViewBuilder private var tokenStatus: some View {
        switch model.remoteState {
        case .loading:
            HStack(spacing: 6) {
                ProgressView().controlSize(.mini)
                Text(L("settings.tokenChecking")).font(.subheadline).foregroundStyle(.secondary)
            }
        case .failed(let detail):
            NoteLabel(text: L("settings.tokenRejected", detail), systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                .textSelection(.enabled)
        case .loaded:
            NoteLabel(text: L("settings.tokenValid"), systemImage: "checkmark.seal", tint: .green)
        case .notConfigured, .viaCli:
            NoteLabel(text: L("settings.tokenSaved"), systemImage: "checkmark.seal", tint: .secondary)
        }
    }

    private func applyPath() {
        if path != model.cloudflaredSetting { model.setCloudflaredPath(path) }
    }

    private func save() {
        model.saveToken(token)
        token = ""
    }

    private var accountSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("settings.account")).font(.subheadline)
            Picker("", selection: Binding(get: { model.accountId }, set: { model.chooseAccount($0) })) {
                if !model.accounts.contains(where: { $0.id == model.accountId }) {
                    Text(model.accountId.isEmpty ? L("settings.accountNone") : model.accountId).tag(model.accountId)
                }
                ForEach(model.accounts, id: \.id) { Text($0.name).tag($0.id) }
            }
            .labelsHidden()
            .onAppear { model.loadAccounts() }
        }
    }

    private var cloudflaredSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("settings.cloudflared")).font(.subheadline)
            TextField(L("settings.cloudflaredAuto"), text: $path)
                .focused($pathFocused)
                .onSubmit { applyPath() }
                .onChange(of: pathFocused) { _, focused in if !focused { applyPath() } }
            Text(model.cloudflaredPath.map { L("settings.cloudflaredFound", $0) } ?? L("settings.cloudflaredMissing"))
                .font(.subheadline).foregroundStyle(.secondary)
            if model.cloudflaredDownloaded {
                HStack(spacing: 8) {
                    Button(L("settings.cloudflaredUpdate")) { model.installCloudflared() }.disabled(model.installing)
                    if model.installing { ProgressView().controlSize(.small) }
                }
                if let error = model.installError {
                    NoteLabel(text: error, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                        .textSelection(.enabled)
                }
            }
            if model.cloudflaredPath == nil { InstallPrompt(model: model) }
        }
    }

    private var idleSection: some View {
        let choices = Array(Set(idleChoices().map(Int.init) + [model.idleMinutes])).sorted()
        return VStack(alignment: .leading, spacing: 6) {
            Text(L("settings.idle")).font(.subheadline)
            Picker("", selection: Binding(get: { model.idleMinutes }, set: { model.setIdleMinutes($0) })) {
                ForEach(choices, id: \.self) { minutes in
                    Text(minutes == 0 ? L("settings.idleNever") : L("settings.idleMinutes", String(minutes))).tag(minutes)
                }
            }
            .labelsHidden()
            .frame(maxWidth: 220, alignment: .leading)
            Text(L("settings.idleNote")).font(.subheadline).foregroundStyle(.secondary)
        }
    }

    private var importSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("settings.import")).font(.subheadline)
            HStack(spacing: 8) {
                Button(L("settings.importButton")) { model.importKubeport() }
                    .disabled(model.importing || !model.coreReady)
                if model.importing { ProgressView().controlSize(.small) }
            }
            if let result = model.importResult {
                NoteLabel(
                    text: result.text,
                    systemImage: result.isError ? "exclamationmark.triangle.fill" : "checkmark.circle",
                    tint: result.isError ? .red : .green,
                    textColor: result.isError ? .red : .primary
                )
                .textSelection(.enabled)
            }
            Text(L("settings.importNote")).font(.subheadline).foregroundStyle(.secondary)
        }
    }

    /// An existing `cloudflared` login: shown so that it can be ended. There is no way to start one
    /// here; the API token replaces it.
    @ViewBuilder private var loginSection: some View {
        if model.cli.loggedIn { loginDetails }
    }

    private var loginDetails: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("settings.cliLogin")).font(.subheadline)
            if model.cli.loggedIn {
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        NoteLabel(text: L("settings.cliLoggedIn"), systemImage: "checkmark.seal", tint: .green, textColor: .primary)
                        Spacer()
                        Button(L("settings.cliLogout"), role: .destructive) { confirmingLogout = true }
                    }
                    detail(L("settings.cliAccount"), shortId(model.cli.accountId))
                    detail(L("settings.cliZone"), shortId(model.cli.zoneId))
                    if model.cli.sinceUnix > 0 {
                        detail(L("settings.cliSince"), Date(timeIntervalSince1970: TimeInterval(model.cli.sinceUnix))
                            .formatted(date: .abbreviated, time: .shortened))
                    }
                    detail(L("settings.cliFile"), (model.cli.certPath as NSString).abbreviatingWithTildeInPath)
                }
                .padding(8).background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
            }
            Text(L("settings.cliHelp")).font(.subheadline).foregroundStyle(.secondary)
        }
    }

    private func detail(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(label).font(.subheadline).foregroundStyle(.secondary).frame(width: 70, alignment: .leading)
            Text(value).font(.system(.subheadline, design: .monospaced)).textSelection(.enabled)
        }
    }

    /// `1a2b3c4d…`: enough to recognise an id, without showing all of it.
    private func shortId(_ id: String) -> String { id.count > 12 ? String(id.prefix(8)) + "…" : id }
}
