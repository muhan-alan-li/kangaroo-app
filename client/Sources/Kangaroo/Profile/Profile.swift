import Foundation

struct Profile: Codable, Equatable {
    var version = 1
    var onboarding = Onboarding()
    var candidate = Candidate()
    var targets = Targets()
    var places = Places()
    var comp = Compensation()
    var eligibility = Eligibility()
    var exclude = Exclusions()

    var isComplete: Bool {
        onboarding.completed_at != nil
            && (!targets.families.isEmpty || !targets.titles.isEmpty)
            && (places.current_city != nil || places.relocate || !places.metros.isEmpty
                || places.remote.enabled || places.catch_all != nil)
    }

    struct Onboarding: Codable, Equatable {
        var completed_at: String?
    }

    struct Candidate: Codable, Equatable {
        var name = ""
        var resume_path = "data/profile/resume.md"
        var resume_name: String?
        var personal_site: String?
        var linkedin: String?
        var skills: [String] = []
    }

    struct Targets: Codable, Equatable {
        var titles: [String] = []
        var families: [String] = []
        var entry = false
        var mid = false
        var senior = false
        var internships = false
        var max_age_days = 7
    }

    struct Places: Codable, Equatable {
        var home = ""
        var current_city: String?
        var arrangements: [String] = []
        var relocate = false
        var metros: [Place] = []
        var catch_all: Place?
        var remote = Remote()
    }

    struct Place: Codable, Equatable {
        var key: String
        var label: String
        var country: String
        var search_location: String?
        var cities: [String]
        var ambiguous_cities: [String]
    }

    struct Remote: Codable, Equatable {
        var enabled = true
        var canada = true
        var us = false
        var canada_key = "remote_canada"
        var other_key = "remote"
    }

    struct Compensation: Codable, Equatable {
        var amount = 0
        var max_amount = 0
        var currency = "CAD"
    }

    struct Eligibility: Codable, Equatable {
        var canada_authorized = false
        var us_authorized = false
        var canada_needs_sponsorship = false
        var us_needs_sponsorship = false
        var willing_to_relocate: Bool?
        var tn_eligible = false
    }

    struct Exclusions: Codable, Equatable {
        var companies: [String] = []
        var titles: [String] = []
    }
}

struct ProfileCatalog {
    struct Roles: Decodable {
        struct Kind: Decodable, Identifiable {
            var key: String
            var label: String
            var blurb: String
            var id: String { key }
        }

        struct Family: Decodable, Identifiable {
            var key: String
            var label: String
            var kind: String
            var id: String { key }
        }

        var kinds: [Kind]
        var families: [Family]
    }

    struct City: Identifiable, Hashable {
        var name: String
        var country: String
        var regionCode: String
        var regionName: String

        var id: String { "\(name)|\(country)|\(regionCode)" }
        var searchLocation: String { "\(name.capitalized), \(regionName)" }
        var label: String {
            "\(searchLocation), \(country == "CA" ? "Canada" : "United States")"
        }
        var place: Profile.Place {
            Profile.Place(
                key: id, label: label, country: country == "CA" ? "canada" : "usa",
                search_location: searchLocation, cities: [name], ambiguous_cities: []
            )
        }
    }

    let roles: Roles
    let cities: [City]

    static let bundled: ProfileCatalog? = try? load()

    private static func load() throws -> ProfileCatalog {
        func contents(_ name: String, _ ext: String) throws -> Data {
            guard let url = Bundle.module.url(forResource: name, withExtension: ext) else {
                throw CocoaError(.fileNoSuchFile)
            }
            return try Data(contentsOf: url)
        }
        let roles = try JSONDecoder().decode(Roles.self, from: contents("roles", "json"))
        let regionsText = String(decoding: try contents("na_admin1", "tsv"), as: UTF8.self)
        var regions: [String: String] = [:]
        for line in regionsText.split(whereSeparator: \.isNewline) {
            let fields = line.split(separator: "\t")
            guard fields.count == 3 else { continue }
            regions["\(fields[0])|\(fields[1])"] = String(fields[2])
        }

        let citiesText = String(decoding: try contents("na_cities", "tsv"), as: UTF8.self)
        var seen = Set<String>()
        let cities: [City] = citiesText.split(whereSeparator: \.isNewline).compactMap { line in
            let fields = line.split(separator: "\t", omittingEmptySubsequences: false)
            guard fields.count >= 6 else { return nil }
            let city = City(
                name: String(fields[0]), country: String(fields[4]), regionCode: String(fields[5]),
                regionName: regions["\(fields[4])|\(fields[5])"] ?? String(fields[5])
            )
            return seen.insert(city.id).inserted ? city : nil
        }
        return ProfileCatalog(roles: roles, cities: cities)
    }

    func searchCities(_ text: String) -> [City] {
        let words = text.split { $0.isWhitespace || $0 == "," }.map(String.init)
        guard !words.isEmpty else { return [] }
        let matches = cities.filter { city in
            words.allSatisfy { word in
                city.label.localizedStandardContains(word)
                    || city.country.caseInsensitiveCompare(word) == .orderedSame
                    || (city.country == "US" && city.regionCode.caseInsensitiveCompare(word) == .orderedSame)
                    || (city.country == "CA" && Self.canadianRegions[city.regionCode] == word.uppercased())
            }
        }
        let cityName = words.first ?? ""
        var prefixes: [City] = []
        var others: [City] = []
        for city in matches {
            if city.name.range(of: cityName, options: [.anchored, .caseInsensitive, .diacriticInsensitive]) != nil {
                prefixes.append(city)
            } else {
                others.append(city)
            }
        }
        return Array((prefixes + others).prefix(12))
    }

    private static let canadianRegions = [
        "01": "AB", "02": "BC", "03": "MB", "04": "NB", "05": "NL", "07": "NS",
        "08": "ON", "09": "PE", "10": "QC", "11": "SK", "12": "YT", "13": "NT", "14": "NU",
    ]
}
