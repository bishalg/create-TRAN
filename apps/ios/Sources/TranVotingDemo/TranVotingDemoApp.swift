import SwiftUI

@main
struct TranVotingDemoApp: App {
    /// UIKit's launch and APNs callbacks, forwarded to the push gateway (`Push/SystemPushGateway.swift`).
    @UIApplicationDelegateAdaptor(TranAppDelegate.self) private var appDelegate

    /// The app's one remote config store (spec 029): made once, at launch, with the app's API,
    /// from what it stored last; the coordinator fetches in the background.
    @State private var config: RemoteConfigStore

    init() {
        // Before any screen runs: uncaught exceptions are reported, then end the app (REQ-ERR-011).
        TranReporting.installUncaughtExceptionHandler()
        _config = State(initialValue: RemoteConfigStore.launch())
    }

    var body: some Scene {
        WindowGroup {
            NavigationCoordinatorView()
                .environment(config)
        }
    }
}
