import AuthenticationServices
import SwiftUI

@main
struct SandiqApp: App {
    @StateObject private var model = Model()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .overlay {
                    // the app switcher takes a picture of the screen
                    if phase == .background || (phase == .inactive && model.stage == .open) {
                        Rectangle().fill(.background).overlay(Image(systemName: "lock.fill").font(.largeTitle).foregroundStyle(.tint)).ignoresSafeArea()
                    }
                }
                .task { await model.start() }
                .onChange(of: phase) { _, now in model.phaseChanged(now) }
                .modifier(TransferReceiver())
        }
    }
}

/// Other password managers, Apple Passwords included, hand their records over
/// through the system: nothing is written to a file.
private struct TransferReceiver: ViewModifier {
    @EnvironmentObject private var model: Model

    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            content.onContinueUserActivity(ASCredentialExchangeActivityType) { activity in
                if let token = activity.userInfo?[ASCredentialImportToken] as? UUID { model.transfer = token }
            }
        } else {
            content
        }
    }
}

private struct RootView: View {
    @EnvironmentObject private var model: Model

    var body: some View {
        switch model.stage {
        case .loading: ProgressView()
        case .connect: ConnectView()
        case .locked: UnlockView { await model.opened() }
        case .open: ListView()
        }
    }
}
