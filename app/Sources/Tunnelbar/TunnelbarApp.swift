import SwiftUI

@main
struct TunnelbarApp: App {
    @State private var model = TunnelbarModel()

    var body: some Scene {
        MenuBarExtra {
            PanelView(model: model)
        } label: {
            HStack(spacing: 3) {
                Image(nsImage: StatusIcon.image(for: model.globalState))
                if model.runningCount > 0 { Text(String(model.runningCount)).monospacedDigit() }
            }
            .accessibilityLabel(model.iconLabel)
        }
        .menuBarExtraStyle(.window)

        // The wide interface. A regular app: it has a Dock icon and shows in Cmd+Tab, and keeps
        // running in the menu bar when this window is closed.
        Window("TunnelBar", id: "main") {
            MainWindow(model: model)
        }
        .defaultSize(width: 920, height: 600)
    }
}
