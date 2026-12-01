// Verifies: REQ-CFG-002 REQ-CFG-005 REQ-CFG-006 REQ-CFG-007 REQ-CFG-008 REQ-DB-011 REQ-DB-012
import Foundation
import Observation

/// What the server has switched on for this app (spec 029, ADR-0048). One store per app, made at
/// launch with the app's API (`launch()`) and handed to the screens through the environment;
/// tests build their own.
///
/// It starts from the configuration it stored last, or the compiled defaults, and never makes a
/// screen wait (REQ-CFG-005). `refresh()` asks the API in the background through `TranHttp` and
/// the endpoint table, one fetch at a time: a `200` is checked, stored and applied, so a `live`
/// flag changes on screen at once while a launch flag keeps its launch value for the run; a `304`
/// or any failure keeps what is there and shows nothing. Screens read `flags`, the generated
/// typed catalogue, never a flag by its name. The thresholds in the answer (and in the stored
/// record, at launch) become the same signals a `426` and the update header raise (REQ-CFG-008).
@MainActor
@Observable
final class RemoteConfigStore {
    /// The stored answer, with its `schema` stamp (REQ-DB-011). Public configuration, not a
    /// credential, so plain `UserDefaults` (the storage guard allows these writes by name).
    static let storageKey = "tran.remote_config"
    /// The `ETag` of the stored answer.
    static let etagKey = "tran.remote_config_etag"
    /// The rollout bucket the device derives from its installation id (REQ-CFG-006).
    static let bucketHeader = "X-Tran-Bucket"

    /// The version thresholds of the caller's platform (REQ-CFG-008).
    struct Thresholds: Equatable, Sendable {
        let minimum: String?
        let recommended: String?
    }

    /// The answer's fixed shape (REQ-CFG-002). The flags are read whole and typed by the generated
    /// reader; the client thresholds by name. `ClientManifestTests` holds the manifest's `reads`
    /// to this type.
    struct Answer: Decodable {
        let config_version: Int
        let flags: WireObject
        let client: WireObject
    }

    /// A JSON object whose members are read at run time; decoding only proves it is an object.
    struct WireObject: Decodable {
        private struct AnyKey: CodingKey {
            var stringValue: String
            var intValue: Int? { nil }
            init(stringValue: String) { self.stringValue = stringValue }
            init?(intValue: Int) { nil }
        }

        init(from decoder: Decoder) throws {
            _ = try decoder.container(keyedBy: AnyKey.self)
        }
    }

    /// Every flag, typed: a `live` one from the latest values, any other from the launch values.
    private(set) var flags: FlagsCatalogue
    private(set) var thresholds: Thresholds
    /// The `config_version` of the configuration in use (`1` before any).
    private(set) var version: Int

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let http: TranHttp
    @ObservationIgnored private let installationId: @MainActor () -> String?
    /// The flag values this run started with; launch flags are read from these until the next launch.
    @ObservationIgnored private let launchValues: [String: Any]
    @ObservationIgnored private var latestValues: [String: Any]
    /// Whether the stored `ETag` belongs to a record in use: one loaded at launch, or an answer
    /// stored this run. Never the `ETag` of a record this build discarded (REQ-DB-012).
    @ObservationIgnored private var revalidates: Bool
    @ObservationIgnored private var inFlight: Task<Bool, Never>?

    /// - Parameters:
    ///   - http: the app's HTTP seam; its `client` is the version the thresholds are compared with
    ///     and its `onStanding` hears what they say.
    ///   - installationId: the push store's installation id (REQ-PSH-010), only ever turned into
    ///     the bucket; `nil` sends no bucket.
    init(
        userDefaults: UserDefaults = .standard,
        http: TranHttp,
        installationId: @escaping @MainActor () -> String?
    ) {
        self.defaults = userDefaults
        self.http = http
        self.installationId = installationId

        var values: [String: Any] = [:]
        var thresholds = Thresholds(minimum: nil, recommended: nil)
        var version = 1
        var revalidates = false
        if let data = userDefaults.object(forKey: Self.storageKey) {
            switch Self.stored(data) {
            case .config(let flags, let stored, let storedVersion):
                values = flags
                thresholds = Thresholds(minimum: stored.0, recommended: stored.1)
                version = storedVersion ?? version
                revalidates = true
            case .newer:
                // Left for the app version that wrote it; its ETag must not turn our fetch into a
                // `304` for a body this build cannot use (REQ-DB-012).
                userDefaults.removeObject(forKey: Self.etagKey)
            case .unreadable:
                userDefaults.removeObject(forKey: Self.storageKey)
                userDefaults.removeObject(forKey: Self.etagKey)
            }
        }
        self.launchValues = values
        self.latestValues = values
        self.flags = Flags.read(launch: values, latest: values)
        self.thresholds = thresholds
        self.version = version
        self.revalidates = revalidates
        // An app learns it is outdated at launch, before its first product call (REQ-CFG-008).
        reportStanding()
    }

    /// The app's store: its API base URL and transport (the debug stubs included), its client
    /// identity, the update center, and the push store's installation id.
    static func launch() -> RemoteConfigStore {
        RemoteConfigStore(
            http: TranHttp(baseUrl: TranApiConfig.baseUrl(), session: TranApiClient.defaultSession),
            installationId: { TranPushStore().installationId })
    }

    /// What the stored configuration cache comes to (REQ-DB-011, REQ-DB-012).
    enum Stored {
        /// Usable: the current version, or an older one read as it is. Never rewritten on read.
        case config(flags: [String: Any], thresholds: (String?, String?), version: Int?)
        /// Written by a newer app version: compiled defaults, the cache left in place.
        case newer
        /// Not a configuration this or an earlier release wrote: deleted, compiled defaults.
        case unreadable
    }

    /// Reads the cached bytes of any version this or an earlier release wrote. Never traps.
    nonisolated static func stored(_ value: Any) -> Stored {
        guard let data = value as? Data,
            let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        else { return .unreadable }
        switch TranStoredSchema.verdict(json["schema"], current: tranStoredConfigSchema()) {
        case .newer: return .newer
        case .unreadable: return .unreadable
        case .use: break
        }
        guard let flags = json["flags"] as? [String: Any] else { return .unreadable }
        var thresholds: (String?, String?) = (nil, nil)
        switch json["client"] {
        case nil, is NSNull: break
        case let client as [String: Any]:
            thresholds = (client["minimum_version"] as? String, client["recommended_version"] as? String)
        default: return .unreadable
        }
        var version: Int?
        if let raw = json["config_version"] {
            guard let number = raw as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID(),
                !CFNumberIsFloatType(number)
            else { return .unreadable }
            version = number.intValue
        }
        return .config(flags: flags, thresholds: thresholds, version: version)
    }

    /// Asks the API for the configuration, in the background (REQ-CFG-005). A call while one is in
    /// flight joins it. Returns whether a new configuration was applied; a `304`, a failure or a
    /// malformed answer keeps what is there and shows nothing.
    @discardableResult
    func refresh() async -> Bool {
        if let inFlight { return await inFlight.value }
        let task = Task { await fetch() }
        inFlight = task
        defer { inFlight = nil }
        return await task.value
    }

    private func fetch() async -> Bool {
        let span = TranRetry.newChildSpan(traceId: TranRetry.newTraceId())
        var request = http.request(.getConfig, traceparent: span.map { formatTraceparentOffline(context: $0) })
        // Only the derived bucket leaves the device; the installation id never reaches this route.
        if let id = installationId() {
            request.setValue(String(tranDeriveBucket(installationId: id)), forHTTPHeaderField: Self.bucketHeader)
        }
        if revalidates, let etag = defaults.string(forKey: Self.etagKey) {
            request.setValue(etag, forHTTPHeaderField: "If-None-Match")
        }
        guard let answer = try? await http.exchange(request),
            (try? JSONDecoder().decode(Answer.self, from: answer.data)) != nil,
            var json = (try? JSONSerialization.jsonObject(with: answer.data)) as? [String: Any],
            let values = json["flags"] as? [String: Any],
            let client = json["client"] as? [String: Any]
        else { return false }
        // Stored as the reader above expects it (REQ-DB-011).
        json["schema"] = Int(tranStoredConfigSchema())
        guard let record = try? JSONSerialization.data(withJSONObject: json) else { return false }

        defaults.set(record, forKey: Self.storageKey)
        if let etag = answer.response.value(forHTTPHeaderField: "ETag") {
            defaults.set(etag, forKey: Self.etagKey)
        } else {
            defaults.removeObject(forKey: Self.etagKey)
        }
        revalidates = true

        latestValues = values
        let catalogue = Flags.read(launch: launchValues, latest: latestValues)
        if catalogue != flags { flags = catalogue }
        let answered = Thresholds(
            minimum: client["minimum_version"] as? String, recommended: client["recommended_version"] as? String)
        if answered != thresholds { thresholds = answered }
        version = (json["config_version"] as? NSNumber)?.intValue ?? version
        reportStanding()
        return true
    }

    /// The thresholds through the Rust `clientStanding`, into the signals `TranHttp` raises for a
    /// `426` (the blocking screen) and the update header (the prompt) (REQ-CFG-008).
    private func reportStanding() {
        let standing = clientStanding(
            client: parseClient(header: http.client), minimum: thresholds.minimum,
            recommended: thresholds.recommended)
        switch standing {
        case .upgradeRequired: http.onStanding(.upgradeRequired)
        case .updateRecommended: http.onStanding(.updateRecommended(version: thresholds.recommended))
        case .supported: break
        }
    }
}
