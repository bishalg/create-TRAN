// Verifies: REQ-CFG-002 REQ-CFG-005 REQ-CFG-006 REQ-CFG-007 REQ-CFG-008
import XCTest

/// The real `RemoteConfigStore` against the scripted API (`SessionStubProtocol`): it starts from
/// what it has, fetches through `TranHttp` with the bucket and, only for a stored record, the
/// ETag; a `200` applies and stores, anything else keeps what it had and shows nothing; the
/// thresholds drive the same signals as a `426` and the update header (spec 029).
@MainActor
final class RemoteConfigTests: XCTestCase {
    private let suite = "RemoteConfigTests"
    private var defaults: UserDefaults!
    private var signals: SignalLog!
    private static let base = URL(string: "http://127.0.0.1:3001")!
    private static let installationId = "2f1c7a5e-8b0d-4c3e-9f6a-1d2e3f4a5b6c"

    override func setUp() {
        super.setUp()
        defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        signals = SignalLog()
        SessionStubProtocol.reset { _ in .failure(.cannotConnectToHost) }
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        super.tearDown()
    }

    private func store(
        installationId: String? = RemoteConfigTests.installationId,
        client: String = "ios/1.0.0"
    ) -> RemoteConfigStore {
        let signals = signals!
        let http = TranHttp(
            baseUrl: Self.base, session: SessionStubProtocol.session(), client: client,
            onStanding: signals.record)
        return RemoteConfigStore(userDefaults: defaults, http: http, installationId: { installationId })
    }

    private func answer(
        notifyMe: Bool, version: Int = 7, minimum: String? = nil, recommended: String? = nil
    ) -> String {
        let client: [String: Any] = [
            "minimum_version": minimum.map { $0 as Any } ?? NSNull(),
            "recommended_version": recommended.map { $0 as Any } ?? NSNull(),
        ]
        let body: [String: Any] = ["config_version": version, "flags": [Flags.notifyMeId: notifyMe], "client": client]
        return String(decoding: try! JSONSerialization.data(withJSONObject: body), as: UTF8.self)
    }

    private func reply(_ reply: SessionStubProtocol.Reply) {
        SessionStubProtocol.reset { _ in reply }
    }

    private func seed(notifyMe: Bool, minimum: String? = nil, recommended: String? = nil, etag: String? = "\"stored\"") {
        var json: [String: Any] = ["config_version": 3, "flags": [Flags.notifyMeId: notifyMe]]
        var client: [String: String] = [:]
        client["minimum_version"] = minimum
        client["recommended_version"] = recommended
        if !client.isEmpty { json["client"] = client }
        defaults.set(try! JSONSerialization.data(withJSONObject: json), forKey: RemoteConfigStore.storageKey)
        if let etag { defaults.set(etag, forKey: RemoteConfigStore.etagKey) }
    }

    private var configRequests: [SessionStubProtocol.Recorded] {
        SessionStubProtocol.requests(to: TranEndpoint.getConfig.path())
    }

    // MARK: - Starting point (REQ-CFG-005)

    func testREQ_CFG_005_startsWithCompiledDefaultsWhenStorageIsEmpty() {
        let store = store()
        XCTAssertEqual(store.flags, Flags.read(launch: [:], latest: [:]))
        XCTAssertFalse(store.flags.notifyMe)
        XCTAssertEqual(store.version, 1)
        XCTAssertEqual(store.thresholds, .init(minimum: nil, recommended: nil))
        XCTAssertTrue(SessionStubProtocol.requests.isEmpty, "constructing the store never fetches")
    }

    func testREQ_CFG_005_startsWithTheStoredConfigurationWithoutWaiting() throws {
        let json: [String: Any] = [
            "config_version": 3,
            "flags": [Flags.notifyMeId: true],
            "client": ["minimum_version": "0.1.0", "recommended_version": "0.2.0"],
        ]
        defaults.set(try JSONSerialization.data(withJSONObject: json), forKey: RemoteConfigStore.storageKey)

        let store = store()
        XCTAssertTrue(store.flags.notifyMe)
        XCTAssertEqual(store.version, 3)
        XCTAssertEqual(store.thresholds, .init(minimum: "0.1.0", recommended: "0.2.0"))
        XCTAssertTrue(SessionStubProtocol.requests.isEmpty)
    }

    // MARK: - The request (REQ-CFG-005, REQ-CFG-006)

    func testREQ_CFG_005_theFetchGoesThroughTheEndpointTableWithTheClientAndATrace() async {
        reply(.status(200, body: answer(notifyMe: false)))
        await store().refresh()
        let request = try! XCTUnwrap(configRequests.first)
        XCTAssertEqual(configRequests.count, 1)
        XCTAssertEqual(request.method, "GET")
        XCTAssertEqual(request.path, ApiContract.basePath + "/config")
        XCTAssertEqual(request.client, "ios/1.0.0")
        XCTAssertNotNil(request.traceparent.flatMap { parseTraceparentOffline(header: $0) })
    }

    func testREQ_CFG_005_ifNoneMatchIsSentOnlyForAStoredRecordLoadedAtLaunch() async {
        reply(.status(304, body: ""))
        seed(notifyMe: true)
        await store().refresh()
        XCTAssertEqual(configRequests.last?.headers["If-None-Match"], "\"stored\"")

        // An ETag with no record behind it (a record this build discarded) is never sent.
        defaults.removePersistentDomain(forName: suite)
        defaults.set("\"orphan\"", forKey: RemoteConfigStore.etagKey)
        SessionStubProtocol.reset { _ in .status(304, body: "") }
        await store().refresh()
        XCTAssertNil(configRequests.last?.headers["If-None-Match"])
    }

    func testREQ_CFG_005_aNewerRecordsETagIsNeverSent() async throws {
        let newer: [String: Any] = ["schema": Int(tranStoredConfigSchema()) + 1, "flags": [Flags.notifyMeId: true]]
        defaults.set(try JSONSerialization.data(withJSONObject: newer), forKey: RemoteConfigStore.storageKey)
        defaults.set("\"newer\"", forKey: RemoteConfigStore.etagKey)
        reply(.status(304, body: ""))
        let store = store()
        XCTAssertFalse(store.flags.notifyMe, "a newer record is not used")
        await store.refresh()
        XCTAssertNil(configRequests.last?.headers["If-None-Match"])
    }

    func testREQ_CFG_005_anAnswerStoredThisRunIsRevalidatedWithItsETag() async {
        reply(.status(200, body: answer(notifyMe: true), headers: ["ETag": "\"v7\""]))
        let store = store()
        await store.refresh()
        XCTAssertNil(configRequests.first?.headers["If-None-Match"])
        await store.refresh()
        XCTAssertEqual(configRequests.last?.headers["If-None-Match"], "\"v7\"")
    }

    func testREQ_CFG_006_theBucketHeaderIsTheFixturesDerivedBucket() async throws {
        let fixture = try XCTUnwrap(RepoFixtures.json("fixtures/flags.json") as? [String: Any])
        let buckets = try XCTUnwrap(fixture["buckets"] as? [[String: Any]])
        XCTAssertFalse(buckets.isEmpty)
        reply(.status(304, body: ""))
        for row in buckets {
            let id = try XCTUnwrap(row["installationId"] as? String)
            let bucket = try XCTUnwrap(row["bucket"] as? Int)
            await store(installationId: id).refresh()
            XCTAssertEqual(configRequests.last?.headers[RemoteConfigStore.bucketHeader], String(bucket), id)
        }
    }

    func testREQ_CFG_006_noInstallationIdSendsNoBucket() async {
        reply(.status(304, body: ""))
        await store(installationId: nil).refresh()
        XCTAssertEqual(configRequests.count, 1)
        XCTAssertNil(configRequests.last?.headers[RemoteConfigStore.bucketHeader])
    }

    func testREQ_CFG_006_theInstallationIdIsNeverSentToTheConfigRoute() async {
        reply(.status(200, body: answer(notifyMe: true)))
        await store().refresh()
        let request = try! XCTUnwrap(configRequests.last)
        let id = Self.installationId
        XCTAssertFalse(request.url.lowercased().contains(id), "not in the URL")
        for (name, value) in request.headers {
            XCTAssertFalse(value.lowercased().contains(id), "not in \(name)")
        }
        XCTAssertFalse(String(decoding: request.raw, as: UTF8.self).lowercased().contains(id), "not in the body")
        XCTAssertTrue(request.raw.isEmpty)
    }

    // MARK: - Answers (REQ-CFG-005, REQ-CFG-007)

    func testREQ_CFG_005_a200AppliesAndStoresTheAnswer() async throws {
        reply(.status(200, body: answer(notifyMe: true, version: 9, minimum: "0.1.0"), headers: ["ETag": "\"v9\""]))
        let store = store()
        let applied = await store.refresh()
        XCTAssertTrue(applied)
        XCTAssertTrue(store.flags.notifyMe)
        XCTAssertEqual(store.version, 9)
        XCTAssertEqual(store.thresholds, .init(minimum: "0.1.0", recommended: nil))
        XCTAssertEqual(defaults.string(forKey: RemoteConfigStore.etagKey), "\"v9\"")

        // Stored with the schema stamp, and read back by the next launch's store.
        let stored = try XCTUnwrap(defaults.data(forKey: RemoteConfigStore.storageKey))
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: stored) as? [String: Any])
        XCTAssertEqual(json["schema"] as? Int, Int(tranStoredConfigSchema()))
        let next = self.store()
        XCTAssertTrue(next.flags.notifyMe)
        XCTAssertEqual(next.version, 9)
    }

    func testREQ_CFG_005_a304KeepsTheStoredConfiguration() async {
        seed(notifyMe: true)
        reply(.status(304, body: ""))
        let store = store()
        let applied = await store.refresh()
        XCTAssertFalse(applied)
        XCTAssertTrue(store.flags.notifyMe)
        XCTAssertEqual(store.version, 3)
        XCTAssertEqual(defaults.string(forKey: RemoteConfigStore.etagKey), "\"stored\"")
    }

    func testREQ_CFG_005_aFailureKeepsTheStoredConfigurationAndShowsNothing() async {
        let failures: [SessionStubProtocol.Reply] = [
            .failure(.notConnectedToInternet),
            .failure(.timedOut),
            .status(500, body: "{}"),
            .status(429, body: "{}", headers: ["Retry-After": "5"]),
            .status(200, body: "not json"),
            .status(200, body: #"{"config_version":1,"flags":[],"client":{}}"#),
            .status(200, body: #"{"config_version":"1","flags":{},"client":{}}"#),
            .status(200, body: #"{"flags":{"notify_me":false},"client":{}}"#),
            .status(200, body: #"{"config_version":1,"flags":{"notify_me":false}}"#),
        ]
        for failure in failures {
            defaults.removePersistentDomain(forName: suite)
            seed(notifyMe: true)
            let stored = defaults.data(forKey: RemoteConfigStore.storageKey)
            reply(failure)
            let store = store()
            let applied = await store.refresh()
            XCTAssertFalse(applied, "\(failure)")
            XCTAssertTrue(store.flags.notifyMe, "\(failure): the stored flag stays")
            XCTAssertEqual(store.version, 3, "\(failure)")
            XCTAssertEqual(defaults.data(forKey: RemoteConfigStore.storageKey), stored, "\(failure): the record stays")
            XCTAssertEqual(defaults.string(forKey: RemoteConfigStore.etagKey), "\"stored\"", "\(failure)")
        }
        // Nothing is shown: the store has no feedback to report to, and no signal was raised.
        XCTAssertEqual(signals.entries, [])
    }

    func testREQ_CFG_005_oneFetchAtATime() async {
        reply(.status(200, body: answer(notifyMe: true), delay: 0.2))
        let store = store()
        async let first = store.refresh()
        async let second = store.refresh()
        let results = await [first, second]
        XCTAssertEqual(results, [true, true], "both callers get the one answer")
        XCTAssertEqual(configRequests.count, 1)
    }

    func testREQ_CFG_007_aLiveFlagChangesAsSoonAsAFetchBringsIt() async {
        seed(notifyMe: true)
        reply(.status(200, body: answer(notifyMe: false)))
        let store = store()
        XCTAssertTrue(store.flags.notifyMe)

        var changed = false
        withObservationTracking { _ = store.flags } onChange: { changed = true }
        await store.refresh()
        XCTAssertTrue(changed, "observers re-render on the change")
        XCTAssertFalse(store.flags.notifyMe, "the kill switch hides the reminder without a restart")
    }

    func testREQ_CFG_005_flagsAreReadLiveFromTheLatestValuesAndOtherwiseFromLaunch() async {
        // `notify_me` is the catalogue's only flag and it is live; the store hands both value sets
        // to the generated reader, which picks per flag (`Flags.read`).
        XCTAssertTrue(Flags.notifyMeLive)
        seed(notifyMe: false)
        reply(.status(200, body: answer(notifyMe: true)))
        let store = store()
        await store.refresh()
        XCTAssertEqual(
            store.flags,
            Flags.read(launch: [Flags.notifyMeId: false], latest: [Flags.notifyMeId: true]))
    }

    // MARK: - When the app fetches (REQ-CFG-005)

    /// SwiftUI's `.task` and `scenePhase` cannot run in a unit test, so this holds the wiring in
    /// the source: one store made at app start and injected, a fetch at launch and on `.active`.
    func testREQ_CFG_005_theAppMakesOneStoreAndFetchesAtLaunchAndOnReturnToTheForeground() throws {
        let sources = RepoFixtures.root.appendingPathComponent("apps/ios/Sources/TranVotingDemo")
        func code(_ file: String) throws -> String {
            try String(contentsOf: sources.appendingPathComponent(file), encoding: .utf8)
        }
        let app = try code("TranVotingDemoApp.swift")
        XCTAssertTrue(app.contains("State(initialValue: RemoteConfigStore.launch())"), "made once, at launch")
        XCTAssertTrue(app.contains(".environment(config)"), "injected")
        XCTAssertFalse(try code("Api/RemoteConfigStore.swift").contains("static let shared"), "no singleton")

        let coordinator = try code("NavigationCoordinatorView.swift")
        XCTAssertTrue(coordinator.contains(".task { await config.refresh() }"), "at launch")
        let foreground = try XCTUnwrap(coordinator.range(of: ".onChange(of: scenePhase)"))
        let block = coordinator[foreground.upperBound...].prefix(240)
        XCTAssertTrue(block.contains("guard phase == .active"), "on return to the foreground")
        XCTAssertTrue(block.contains("await config.refresh()"), "on return to the foreground")
    }

    // MARK: - Thresholds (REQ-CFG-008)

    func testREQ_CFG_008_aStoredMinimumAboveThisVersionBlocksAtLaunch() {
        seed(notifyMe: false, minimum: "1.4.0")
        _ = store(client: "ios/1.0.0")
        XCTAssertEqual(signals.entries, [.upgradeRequired])
    }

    func testREQ_CFG_008_aFetchedRecommendedVersionOffersThePrompt() async {
        reply(.status(200, body: answer(notifyMe: false, minimum: "0.1.0", recommended: "1.5.0")))
        let store = store(client: "ios/1.0.0")
        XCTAssertEqual(signals.entries, [])
        await store.refresh()
        XCTAssertEqual(signals.entries, [.updateRecommended(version: "1.5.0")])
    }

    func testREQ_CFG_008_aFetchedMinimumAboveThisVersionBlocks() async {
        reply(.status(200, body: answer(notifyMe: false, minimum: "2.0.0", recommended: "2.1.0")))
        await store(client: "ios/1.0.0").refresh()
        XCTAssertEqual(signals.entries, [.upgradeRequired])
    }

    func testREQ_CFG_008_aSupportedVersionRaisesNothing() async {
        reply(.status(200, body: answer(notifyMe: false, minimum: "0.1.0", recommended: "1.0.0")))
        await store(client: "ios/1.0.0").refresh()
        XCTAssertEqual(signals.entries, [])
    }

    func testREQ_CFG_008_theThresholdsDriveTheSameBlockingScreenAndPrompt() async {
        let center = TranUpdateCenter(defaults: defaults)
        reply(.status(200, body: answer(notifyMe: false, minimum: "0.1.0", recommended: "1.5.0")))
        await store(client: "ios/1.0.0").refresh()
        signals.entries.forEach(center.receive)
        XCTAssertEqual(center.offer?.recommendedVersion, "1.5.0", "the dismissible prompt")
        XCTAssertFalse(center.required)

        seed(notifyMe: false, minimum: "1.4.0")
        signals = SignalLog()
        _ = store(client: "ios/1.0.0")
        signals.entries.forEach(center.receive)
        XCTAssertTrue(center.required, "the blocking screen")
    }
}
