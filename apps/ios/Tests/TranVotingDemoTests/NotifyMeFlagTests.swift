// Verifies: REQ-CFG-007 REQ-PSH-008
import XCTest

/// The reminder ships dark (spec 029): the control is on screen only when the `notify_me` flag is
/// on, push is available and the verdict is "not yet eligible", and a fetch that turns the flag
/// off takes it away without a restart. `VotingHomeView` shows the control exactly when
/// `TranNotifyPermission.isShown` says so, reading the store's observable `flags`.
@MainActor
final class NotifyMeFlagTests: XCTestCase {
    private let suite = "NotifyMeFlagTests"
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        super.tearDown()
    }

    private func notify(push available: Bool) -> TranNotifyPermission {
        TranNotifyPermission(
            gateway: FakePermissionGateway([.notifications: .notDetermined]),
            push: FakePushGateway(available: available))
    }

    private func catalogue(_ on: Bool) -> FlagsCatalogue {
        Flags.read(launch: [:], latest: [Flags.notifyMeId: on])
    }

    func testREQ_CFG_007_theControlNeedsTheFlagPushAndANotYetEligibleVerdict() {
        for flag in [false, true] {
            for push in [false, true] {
                for below in [false, true] {
                    XCTAssertEqual(
                        notify(push: push).isShown(flags: catalogue(flag), belowMinimum: below),
                        flag && push && below,
                        "flag \(flag), push \(push), not yet eligible \(below)")
                }
            }
        }
    }

    func testREQ_CFG_007_theCompiledDefaultHidesTheControl() {
        XCTAssertFalse(Flags.notifyMeDefault, "ships dark")
        XCTAssertFalse(notify(push: true).isShown(flags: Flags.read(launch: nil, latest: nil), belowMinimum: true))
    }

    func testREQ_CFG_007_aFetchThatSwitchesTheFlagOffHidesTheControlWithoutARestart() async throws {
        let stored: [String: Any] = ["config_version": 2, "flags": [Flags.notifyMeId: true]]
        defaults.set(try JSONSerialization.data(withJSONObject: stored), forKey: RemoteConfigStore.storageKey)
        SessionStubProtocol.reset { _ in
            .status(200, body: #"{"config_version":3,"flags":{"notify_me":false},"client":{}}"#)
        }
        let store = RemoteConfigStore(
            userDefaults: defaults,
            http: TranHttp(
                baseUrl: URL(string: "http://127.0.0.1:3001")!, session: SessionStubProtocol.session(),
                onStanding: { _ in }),
            installationId: { nil })
        let notify = notify(push: true)
        XCTAssertTrue(notify.isShown(flags: store.flags, belowMinimum: true))

        // What the screen's body reads is observed, so the switch re-renders it.
        var rerendered = false
        withObservationTracking {
            _ = notify.isShown(flags: store.flags, belowMinimum: true)
        } onChange: {
            rerendered = true
        }
        await store.refresh()

        XCTAssertTrue(rerendered)
        XCTAssertFalse(notify.isShown(flags: store.flags, belowMinimum: true))
    }
}
