import Foundation

indirect enum JSONValue: Codable, Equatable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    init(from decoder: Decoder) throws {
        let data = try decoder.singleValueContainer()
        if data.decodeNil() { self = .null }
        else if let value = try? data.decode(Bool.self) { self = .bool(value) }
        else if let value = try? data.decode(Double.self) { self = .number(value) }
        else if let value = try? data.decode(String.self) { self = .string(value) }
        else if let value = try? data.decode([JSONValue].self) { self = .array(value) }
        else { self = try .object(data.decode([String: JSONValue].self)) }
    }

    func encode(to encoder: Encoder) throws {
        var data = encoder.singleValueContainer()
        switch self {
        case .null: try data.encodeNil()
        case let .bool(value): try data.encode(value)
        case let .number(value): try data.encode(value)
        case let .string(value): try data.encode(value)
        case let .array(value): try data.encode(value)
        case let .object(value): try data.encode(value)
        }
    }

    subscript(_ key: String) -> JSONValue? { objectValue?[key] }
    var stringValue: String? { if case let .string(value) = self { return value }; return nil }
    var objectValue: [String: JSONValue]? { if case let .object(value) = self { return value }; return nil }
    var arrayValue: [JSONValue]? { if case let .array(value) = self { return value }; return nil }
}

struct PostingLocationAlternative: Decodable, Hashable {
    let raw: String
    let location: PostingLocation

    var label: String {
        if location.remote || location.city != nil {
            return location.label ?? raw
        }
        return raw
    }
}

struct PostingLocation: Decodable, Hashable {
    let city: String?
    let region: String?
    let country: String?
    let countries: [String]
    let remote: Bool
    let multiple: Bool
    let alternatives: [PostingLocationAlternative]?
    let reportedCount: Int?

    private enum CodingKeys: String, CodingKey {
        case city, region, country, countries, remote, multiple, alternatives
        case reportedCount = "reported_count"
    }

    private var countryCodes: [String] {
        countries.isEmpty ? [country].compactMap { $0 } : countries
    }

    var filters: [PostingLocationFilter] {
        if let alternatives, !alternatives.isEmpty {
            return alternatives.flatMap { $0.location.filters }
        }
        var choices = countryCodes.map(PostingLocationFilter.country)
        if remote {
            choices.append(.remote)
        } else if !multiple {
            if let region { choices.append(.region(name: region, country: country)) }
            if let city { choices.append(.city(name: city, region: region, country: country)) }
        }
        return choices
    }

    var label: String? {
        let count = max(reportedCount ?? 0, alternatives?.count ?? 0)
        if count > 1 { return "\(count) locations" }
        if remote || multiple {
            return ([remote ? "Remote" : "Multiple locations"] + countryCodes.map(Self.countryName))
                .joined(separator: ", ")
        }
        return Self.placeLabel(city: city, region: region, country: country)
    }

    var tooltip: String? {
        let known = (alternatives ?? []).map(\.label)
        let omitted = max(0, (reportedCount ?? 0) - known.count)
        if known.isEmpty && omitted > 0 {
            return "The source lists \(omitted) locations without identifying them."
        }
        guard !known.isEmpty else { return nil }
        let pending = omitted == 1 ? "1 location unavailable" : "\(omitted) locations unavailable"
        return (known + (omitted > 0 ? [pending] : [])).joined(separator: "\n")
    }

    static func countryName(_ code: String) -> String {
        Locale.current.localizedString(forRegionCode: code) ?? code
    }

    static func placeLabel(city: String?, region: String?, country: String?) -> String? {
        let parts = [city?.capitalized, region, country.map(countryName)].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }
}

enum PostingLocationFilter: Hashable {
    enum Group: String, CaseIterable {
        case countries = "Countries"
        case regions = "States & Provinces"
        case cities = "Cities"
    }

    case city(name: String, region: String?, country: String?)
    case region(name: String, country: String?)
    case country(String)
    case remote

    var group: Group? {
        switch self {
        case .city: .cities
        case .region: .regions
        case .country: .countries
        case .remote: nil
        }
    }

    var label: String {
        switch self {
        case let .city(name, region, country):
            PostingLocation.placeLabel(city: name, region: region, country: country) ?? name
        case let .region(name, country):
            PostingLocation.placeLabel(city: nil, region: name, country: country) ?? name
        case let .country(code):
            PostingLocation.countryName(code)
        case .remote:
            "Remote"
        }
    }

    func matches(_ row: PostingRow) -> Bool {
        row.normalizedLocation?.filters.contains(self) ?? false
    }
}

struct PostingRow: Decodable, Identifiable, Hashable {
    let id: String
    let company: String
    let title: String
    let location: String?
    let normalizedLocation: PostingLocation?
    let url: String?
    let source: String
    let ats: String?
    let tier: String?
    let score: Int?
    let ageDays: Int?
    let posted: String?
    let expiresOn: String?
    let briefStatus: String?
    let hasText: Bool
    let appliedAt: String?

    var normalizedLocationText: String? {
        normalizedLocation?.label
    }

    var locationTooltip: String? {
        normalizedLocation?.tooltip
            ?? (normalizedLocation?.multiple == true && normalizedLocation?.remote == false ? location : nil)
            ?? normalizedLocationText
    }

    private enum CodingKeys: String, CodingKey {
        case id
        case company
        case title
        case location
        case normalizedLocation = "normalized_location"
        case url
        case source
        case ats
        case tier
        case score
        case ageDays = "age_days"
        case posted
        case expiresOn = "expires_on"
        case briefStatus = "brief_status"
        case hasText = "has_text"
        case appliedAt = "applied_at"
    }
}

struct BriefDetail: Decodable {
    let status: String
    let engine: String?
    let generatedAt: String?
    let error: String?
    let payload: JSONValue

    private enum CodingKeys: String, CodingKey {
        case status
        case engine
        case generatedAt = "generated_at"
        case error
        case payload
    }
}

struct PostingSummary: Decodable {
    let requiredQualifications: [String]
    let responsibilities: [String]
    let preferredQualifications: [String]
    let workConditions: [String]

    private enum CodingKeys: String, CodingKey {
        case requiredQualifications = "required_qualifications"
        case responsibilities
        case preferredQualifications = "preferred_qualifications"
        case workConditions = "work_conditions"
    }
}

struct PostingDetail: Decodable {
    let row: PostingRow
    let rawId: String?
    let salaryRaw: String?
    let keywords: [String]
    let skillsHave: [String]
    let skillsGap: [String]
    let emails: [String]
    let levelIi: Bool
    let requiresUsWorkAuth: Bool
    let belowCompFloor: Bool
    let firstSeenAt: String?
    let lastSeenAt: String?
    let description: String?
    let descriptionSource: String?
    let summary: PostingSummary?
    let brief: BriefDetail?

    private enum CodingKeys: String, CodingKey {
        case row
        case rawId = "raw_id"
        case salaryRaw = "salary_raw"
        case keywords
        case skillsHave = "skills_have"
        case skillsGap = "skills_gap"
        case emails
        case levelIi = "level_ii"
        case requiresUsWorkAuth = "requires_us_work_auth"
        case belowCompFloor = "below_comp_floor"
        case firstSeenAt = "first_seen_at"
        case lastSeenAt = "last_seen_at"
        case description
        case descriptionSource = "description_source"
        case summary
        case brief
    }
}

struct TierOption: Decodable, Identifiable, Hashable {
    let key: String
    let label: String
    var id: String { key }
}

struct LastScan: Decodable {
    let mode: String
    let status: String
    let startedAt: String
    let finishedAt: String?

    private enum CodingKeys: String, CodingKey {
        case mode
        case status
        case startedAt = "started_at"
        case finishedAt = "finished_at"
    }
}

enum ScanState: Decodable, Equatable {
    case idle
    case running(mode: String)
    case error(String)

    private enum Variant: String, CodingKey { case running = "Running", error = "Error", mode }

    init(from decoder: Decoder) throws {
        if (try? decoder.singleValueContainer().decode(String.self)) == "Idle" {
            self = .idle
            return
        }
        let values = try decoder.container(keyedBy: Variant.self)
        if let message = try values.decodeIfPresent(String.self, forKey: .error) {
            self = .error(message)
        } else {
            let running = try values.nestedContainer(keyedBy: Variant.self, forKey: .running)
            self = try .running(mode: running.decode(String.self, forKey: .mode))
        }
    }
}

enum InferenceProvider: String, CaseIterable, Codable, Identifiable {
    case openRouter = "open_router"
    case deepSeek = "deep_seek"
    case openAI = "open_ai"
    case claude
    case cerebras
    case custom

    var id: Self { self }

    var title: String {
        switch self {
        case .openRouter: "OpenRouter"
        case .deepSeek: "DeepSeek"
        case .openAI: "OpenAI"
        case .claude: "Claude"
        case .cerebras: "Cerebras"
        case .custom: "Custom (OpenAI-compatible)"
        }
    }
}

struct InferenceSettings: Codable, Equatable {
    var provider: InferenceProvider = .deepSeek
    var baseURL = ""
    var model = ""
    var workspaceID = ""

    private enum CodingKeys: String, CodingKey {
        case provider, baseURL = "base_url", model, workspaceID = "workspace_id"
    }
}

struct InferenceModel: Decodable, Identifiable {
    let id: String
    let name: String
}

struct DashboardSnapshot: Decodable {
    let livePostings: Int
    let seenCount: Int
    let lastScan: LastScan?
    let databasePath: String
    let hasDatabase: Bool
    let configFiles: Int
    let scanState: ScanState
    let open: [PostingRow]
    let shortlisted: [PostingRow]
    let applied: [PostingRow]
    let briefsEnabled: Bool
    let boardTotal: Int
    let boardOk: Int
    let boardFailing: Int
    let boardBroken: Int
    let settings: JSONValue
    let inference: InferenceSettings?
    let supportsInference: Bool?
    let profile: Profile?
    let tiers: [TierOption]

    private enum CodingKeys: String, CodingKey {
        case livePostings = "live_postings"
        case seenCount = "seen_count"
        case lastScan = "last_scan"
        case databasePath = "database_path"
        case hasDatabase = "has_database"
        case configFiles = "config_files"
        case scanState = "scan_state"
        case open
        case shortlisted
        case applied
        case briefsEnabled = "briefs_enabled"
        case boardTotal = "board_total"
        case boardOk = "board_ok"
        case boardFailing = "board_failing"
        case boardBroken = "board_broken"
        case settings
        case inference
        case supportsInference = "supports_inference"
        case profile
        case tiers
    }
}

struct EventEnvelope: Decodable {
    let type: String
    let event: Event

    enum Event: Decodable {
        case updateReady
        case dashboard(DashboardSnapshot)
        case postingDetail(PostingDetail)
        case scanStatus(ScanState)
        case briefUpdated(BriefUpdate)
        case resume(Resume)
        case profileSaved(Outcome)
        case inferenceModels(ModelCatalog)
        case inferenceSaved(InferenceOutcome)
        case inferenceChecked(InferenceOutcome)
        case error(Failure)
        case unsupported

        struct BriefUpdate: Decodable {
            let postingId: String
            let state: String
            private enum CodingKeys: String, CodingKey { case postingId = "posting_id", state }
        }
        struct Resume: Decodable { let text: String? }
        struct Outcome: Decodable { let ok: Bool; let message: String? }
        struct InferenceOutcome: Decodable {
            let requestID: String
            let error: String?
            private enum CodingKeys: String, CodingKey { case requestID = "request_id", error }
        }
        struct ModelCatalog: Decodable {
            let requestID: String
            let models: [InferenceModel]
            let error: String?
            private enum CodingKeys: String, CodingKey { case requestID = "request_id", models, error }
        }
        struct Failure: Decodable { let message: String; let source: String }

        private enum Variant: String, CodingKey {
            case updateReady = "UpdateReady"
            case dashboard = "Dashboard", postingDetail = "PostingDetail", scanStatus = "ScanStatus"
            case briefUpdated = "BriefUpdated", resume = "Resume", profileSaved = "ProfileSaved"
            case inferenceModels = "InferenceModels", inferenceSaved = "InferenceSaved", inferenceChecked = "InferenceChecked", error = "Error"
        }

        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: Variant.self)
            switch values.allKeys.first {
            case .updateReady: self = .updateReady
            case .dashboard: self = try .dashboard(values.decode(DashboardSnapshot.self, forKey: .dashboard))
            case .postingDetail: self = try .postingDetail(values.decode(PostingDetail.self, forKey: .postingDetail))
            case .scanStatus: self = try .scanStatus(values.decode(ScanState.self, forKey: .scanStatus))
            case .briefUpdated: self = try .briefUpdated(values.decode(BriefUpdate.self, forKey: .briefUpdated))
            case .resume: self = try .resume(values.decode(Resume.self, forKey: .resume))
            case .profileSaved: self = try .profileSaved(values.decode(Outcome.self, forKey: .profileSaved))
            case .inferenceModels: self = try .inferenceModels(values.decode(ModelCatalog.self, forKey: .inferenceModels))
            case .inferenceSaved: self = try .inferenceSaved(values.decode(InferenceOutcome.self, forKey: .inferenceSaved))
            case .inferenceChecked: self = try .inferenceChecked(values.decode(InferenceOutcome.self, forKey: .inferenceChecked))
            case .error: self = try .error(values.decode(Failure.self, forKey: .error))
            case nil: self = .unsupported
            }
        }
    }
}

struct CommandEnvelope<Payload: Encodable>: Encodable {
    var type: String { "command" }
    let name: String
    let payload: Payload?

    private struct Key: CodingKey {
        let stringValue: String
        var intValue: Int? { nil }
        init(stringValue: String) { self.stringValue = stringValue }
        init?(intValue: Int) { return nil }
    }

    func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: Key.self)
        try values.encode(type, forKey: Key(stringValue: "type"))
        let command = Key(stringValue: "command")
        if let payload {
            var variant = values.nestedContainer(keyedBy: Key.self, forKey: command)
            try variant.encode(payload, forKey: Key(stringValue: name))
        } else {
            try values.encode(name, forKey: command)
        }
    }
}
