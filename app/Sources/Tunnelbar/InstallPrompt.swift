import SwiftUI

/// Shown while `cloudflared` is missing: offers to download it from Cloudflare's release, after a
/// confirmation that says what is downloaded and where it goes.
struct InstallPrompt: View {
    let model: TunnelbarModel
    @State private var confirming = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            NoteLabel(text: L("panel.noCloudflared"), systemImage: "exclamationmark.triangle.fill", tint: .orange)
            if model.installing {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(L("install.running")).font(.subheadline).foregroundStyle(.secondary)
                }
            } else if confirming {
                Text(L("install.confirm")).font(.subheadline)
                HStack {
                    Button(L("install.yes")) {
                        confirming = false
                        model.installCloudflared()
                    }
                    .keyboardShortcut(.defaultAction)
                    Button(L("form.cancel")) { confirming = false }
                }
            } else {
                Button(L("install.get")) { confirming = true }
            }
            if let error = model.installError {
                NoteLabel(text: error, systemImage: "exclamationmark.triangle.fill", tint: .red, textColor: .primary)
                    .textSelection(.enabled)
            }
        }
    }
}
