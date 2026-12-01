// Verifies: REQ-LOAD-007 REQ-VER-009 REQ-CFG-005
import XCTest

/// The debug-only transport stubs behind the pending screenshots and UI tests: a request that never
/// answers, so a check is held open past the indicator delay without a live API; and an API that
/// no longer serves this version, for the `upgrade_required` given; and a config route that only
/// ever says "not modified", so a `flag` given seeded in the store's storage stays as seeded.
final class TranApiStubTests: XCTestCase {
    private func defaults(_ stub: String?) -> UserDefaults {
        let defaults = UserDefaults(suiteName: "TranApiStubTests")!
        defaults.removePersistentDomain(forName: "TranApiStubTests")
        if let stub { defaults.set(stub, forKey: TranApiStub.key) }
        return defaults
    }

    func testOnlyTheNamedStubsInstallAProtocol() {
        XCTAssertTrue(TranApiStub.protocolClasses(defaults: defaults(nil)).isEmpty)
        XCTAssertTrue(TranApiStub.protocolClasses(defaults: defaults("")).isEmpty)
        XCTAssertTrue(TranApiStub.protocolClasses(defaults: defaults("refuse")).isEmpty)
        let classes = TranApiStub.protocolClasses(defaults: defaults("hang"))
        XCTAssertEqual(classes.count, 1)
        XCTAssertTrue(classes.first == TranHangingURLProtocol.self)
        let upgrade = TranApiStub.protocolClasses(defaults: defaults("upgrade_required"))
        XCTAssertEqual(upgrade.count, 1)
        XCTAssertTrue(upgrade.first == TranUpgradeRequiredURLProtocol.self)
        let kept = TranApiStub.protocolClasses(defaults: defaults("config_kept"))
        XCTAssertEqual(kept.count, 1)
        XCTAssertTrue(kept.first == TranConfigKeptURLProtocol.self)
    }

    /// Stubs combine, comma-separated; the config stub goes first so it answers its own route.
    func testStubsCombineWithTheConfigStubFirst() {
        let classes = TranApiStub.protocolClasses(defaults: defaults("upgrade_required,config_kept"))
        XCTAssertEqual(classes.count, 2)
        XCTAssertTrue(classes.first == TranConfigKeptURLProtocol.self)
        XCTAssertTrue(classes.last == TranUpgradeRequiredURLProtocol.self)
    }

    /// The config route answers `304`; every other request is left to the network.
    @MainActor
    func testTheConfigKeptStubAnswersOnlyTheConfigRouteWithNotModified() async throws {
        let base = URL(string: "http://127.0.0.1:3001")!
        let http = TranHttp(baseUrl: base, session: SessionStubProtocol.session(), onStanding: { _ in })
        XCTAssertTrue(TranConfigKeptURLProtocol.canInit(with: http.request(.getConfig)))
        for endpoint in TranEndpoint.allCases where endpoint != .getConfig {
            XCTAssertFalse(TranConfigKeptURLProtocol.canInit(with: http.request(endpoint)), endpoint.rawValue)
        }

        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [TranConfigKeptURLProtocol.self]
        let suite = "TranApiStubTests.config"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        let seeded: [String: Any] = ["flags": [Flags.notifyMeId: true]]
        defaults.set(try JSONSerialization.data(withJSONObject: seeded), forKey: RemoteConfigStore.storageKey)
        let store = RemoteConfigStore(
            userDefaults: defaults,
            http: TranHttp(baseUrl: base, session: URLSession(configuration: configuration), onStanding: { _ in }),
            installationId: { nil })

        let applied = await store.refresh()
        XCTAssertFalse(applied)
        XCTAssertTrue(store.flags.notifyMe, "the seeded value stays")
    }

    /// Every product route answers `426 client.upgrade_required`; health still answers.
    func testTheUpgradeRequiredStubBlocksProductRoutesOnly() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [TranUpgradeRequiredURLProtocol.self]
        let signals = SignalLog()
        let client = TranApiClient(
            baseUrl: URL(string: "http://127.0.0.1:3001")!,
            session: URLSession(configuration: configuration),
            retry: TranRetry(sleep: { _ in }, random: { 0 }),
            onStanding: signals.record)

        try await client.checkHealth()
        do {
            try await client.confirmEligibility(age: 20, countryCode: "NP")
            XCTFail("a product route must answer 426")
        } catch let failure as TranRequestFailure {
            XCTAssertEqual(failure.code, .clientUpgradeRequired)
            XCTAssertEqual(failure.status, 426)
            XCTAssertEqual(failure.spec.presentation, .screen)
            XCTAssertFalse(failure.spec.retryable, "sent once: a 426 is not retried")
        }
        XCTAssertEqual(signals.entries, [.upgradeRequired])
    }

    func testAHangingRequestNeverAnswersAndEndsWhenCancelled() async {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [TranHangingURLProtocol.self]
        let session = URLSession(configuration: configuration)
        let request = Task {
            try await session.data(from: URL(string: "http://127.0.0.1:3001" + ApiContract.healthPath)!)
        }
        request.cancel()
        do {
            _ = try await request.value
            XCTFail("a hanging request must never answer")
        } catch {
            XCTAssertEqual(TranRequestFailure.classify(error).code, .requestCancelled)
        }
    }
}
