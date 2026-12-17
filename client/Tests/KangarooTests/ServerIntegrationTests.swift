import Foundation
import XCTest
@testable import Kangaroo

final class ServerIntegrationTests: XCTestCase {
    func testPostingDetailDecodesExtractedSectionsAndAcceptsAnOlderServer() throws {
        let detail = #"""
            {"row":{"id":"fixture","company":"Example","title":"Developer","source":"ats","has_text":true},
             "keywords":[],"skills_have":[],"skills_gap":[],"emails":[],
             "level_ii":false,"requires_us_work_auth":false,"below_comp_floor":false}
            """#
        let oldServer = try JSONDecoder().decode(PostingDetail.self, from: Data(detail.utf8))
        XCTAssertNil(oldServer.summary)

        let summary = #"""
            ,"summary":{
              "required_qualifications":["Bachelor’s degree or equivalent experience"],
              "responsibilities":["Build internal tools"],
              "preferred_qualifications":["Experience with PostgreSQL is a plus"],
              "work_conditions":["Two days per week in the office"]
            }}
            """#
        let currentServer = try JSONDecoder().decode(
            PostingDetail.self, from: Data((detail.dropLast() + summary).utf8)
        )
        let sections = try XCTUnwrap(currentServer.summary)
        XCTAssertEqual(sections.requiredQualifications, ["Bachelor’s degree or equivalent experience"])
        XCTAssertEqual(sections.responsibilities, ["Build internal tools"])
        XCTAssertEqual(sections.preferredQualifications, ["Experience with PostgreSQL is a plus"])
        XCTAssertEqual(sections.workConditions, ["Two days per week in the office"])
    }

    func testTableLocationUsesNormalizedFieldsAndKeepsTheOriginalAvailable() throws {
        let canada = Locale.current.localizedString(forRegionCode: "CA") ?? "CA"
        let cases: [(String, String, String?)] = [
            ("Greater Vancouver Area",
             #"{"city":"vancouver","region":"British Columbia","country":"CA","countries":["CA"],"remote":false,"multiple":false}"#,
             "Vancouver, British Columbia, \(canada)"),
            ("Work from home",
             #"{"country":"CA","countries":["CA"],"remote":true,"multiple":false}"#,
             "Remote, \(canada)"),
            ("2 Locations",
             #"{"countries":[],"remote":false,"multiple":true,"reported_count":2}"#,
             "2 locations"),
            ("Burnaby, BC", "null", nil),
        ]
        for (original, normalized, expected) in cases {
            let wire = """
                {"id":"fixture","company":"Test","title":"Developer","source":"ats","has_text":false,
                 "location":"\(original)","normalized_location":\(normalized)}
                """
            let row = try JSONDecoder().decode(PostingRow.self, from: Data(wire.utf8))
            XCTAssertEqual(row.normalizedLocationText, expected)
            XCTAssertEqual(row.location, original)
            if original == "2 Locations" {
                XCTAssertEqual(row.locationTooltip, "The source lists 2 locations without identifying them.")
            }
        }
    }

    func testMultipleLocationsExposeTheNamesInTheTooltipAndMatchEachPlace() throws {
        let wire = #"""
            {"id":"fixture","company":"Test","title":"Developer","source":"ats","has_text":false,
             "location":"2 Locations","normalized_location":{
               "countries":["CA","US"],"remote":false,"multiple":true,"reported_count":2,"alternatives":[
                 {"raw":"Vancouver, BC","location":{"city":"vancouver","region":"British Columbia","country":"CA","countries":["CA"],"remote":false,"multiple":false}},
                 {"raw":"Seattle, WA","location":{"city":"seattle","region":"Washington","country":"US","countries":["US"],"remote":false,"multiple":false}}
               ]}}
            """#
        let row = try JSONDecoder().decode(PostingRow.self, from: Data(wire.utf8))
        XCTAssertEqual(row.normalizedLocationText, "2 locations")
        XCTAssertEqual(row.locationTooltip?.split(separator: "\n").count, 2)
        XCTAssertTrue(row.locationTooltip?.contains("Vancouver, British Columbia") == true)
        XCTAssertTrue(row.locationTooltip?.contains("Seattle, Washington") == true)
        XCTAssertTrue(PostingLocationFilter.city(name: "vancouver", region: "British Columbia", country: "CA").matches(row))
        XCTAssertTrue(PostingLocationFilter.region(name: "Washington", country: "US").matches(row))
        XCTAssertTrue(PostingLocationFilter.country("CA").matches(row))
        XCTAssertTrue(PostingLocationFilter.country("US").matches(row))
        XCTAssertFalse(PostingLocationFilter.country("GB").matches(row))
    }

    func testGeographicFiltersUseNormalizedFieldsEvenWithoutASearchTier() throws {
        func posting(_ location: String, normalized: String) throws -> PostingRow {
            let wire = """
                {"id":"fixture","company":"Test","title":"Developer","source":"ats","has_text":false,
                 "location":"\(location)","normalized_location":\(normalized)}
                """
            return try JSONDecoder().decode(PostingRow.self, from: Data(wire.utf8))
        }
        let richmondBC = try posting("Richmond, BC", normalized:
            #"{"city":"richmond","region":"British Columbia","country":"CA","countries":["CA"],"remote":false,"multiple":false}"#)
        let richmondVA = try posting("Richmond, VA", normalized:
            #"{"city":"richmond","region":"Virginia","country":"US","countries":["US"],"remote":false,"multiple":false}"#)
        let remote = try posting("Remote (Richmond, BC)", normalized:
            #"{"country":"CA","countries":["CA"],"remote":true,"multiple":false}"#)
        let remoteAcrossCountries = try posting("Remote in Canada or the US", normalized:
            #"{"countries":["CA","US"],"remote":true,"multiple":true}"#)
        let provinceOnly = try posting("Ontario", normalized:
            #"{"region":"Ontario","country":"CA","countries":["CA"],"remote":false,"multiple":false}"#)
        let unresolved = try posting("2 Locations", normalized:
            #"{"countries":[],"remote":false,"multiple":true}"#)

        let city = PostingLocationFilter.city(name: "richmond", region: "British Columbia", country: "CA")
        let province = PostingLocationFilter.region(name: "British Columbia", country: "CA")
        let state = PostingLocationFilter.region(name: "Virginia", country: "US")
        let country = PostingLocationFilter.country("CA")
        XCTAssertNil(richmondBC.tier)
        XCTAssertTrue(city.matches(richmondBC))
        XCTAssertFalse(city.matches(richmondVA))
        XCTAssertFalse(city.matches(remote))
        XCTAssertFalse(city.matches(unresolved))
        XCTAssertTrue(province.matches(richmondBC))
        XCTAssertFalse(province.matches(remote))
        XCTAssertTrue(state.matches(richmondVA))
        XCTAssertFalse(state.matches(richmondBC))
        XCTAssertTrue(PostingLocationFilter.region(name: "Ontario", country: "CA").matches(provinceOnly))
        XCTAssertTrue(country.matches(provinceOnly))
        XCTAssertTrue(country.matches(remote))
        XCTAssertTrue(country.matches(remoteAcrossCountries))
        XCTAssertTrue(PostingLocationFilter.country("US").matches(remoteAcrossCountries))
        XCTAssertFalse(country.matches(richmondVA))
        XCTAssertTrue(PostingLocationFilter.remote.matches(remote))
        XCTAssertFalse(PostingLocationFilter.remote.matches(richmondBC))
        XCTAssertEqual(unresolved.normalizedLocation?.filters, [])
    }

    @MainActor
    func testProfileAndPreferencesRoundTripThroughRust() async throws {
        guard let path = ProcessInfo.processInfo.environment["KANGAROO_TEST_SERVER"] else {
            throw XCTSkip("Run make test-swift to provide the Rust server.")
        }
        let executable = URL(fileURLWithPath: path)
        let root = URL(fileURLWithPath: "/tmp/kangaroo-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let socketPath = root.appendingPathComponent("test.sock").path
        let workspace = Workspace(root: root, socketPath: socketPath, server: nil)

        func launchHelper() throws -> Process {
            let helper = Process()
            helper.executableURL = executable
            helper.arguments = ["--headless", "--socket", socketPath, "--db", root.appendingPathComponent("test.db").path]
            helper.currentDirectoryURL = root
            var environment = ProcessInfo.processInfo.environment
            environment["KANGAROO_ROOT"] = root.path
            // Keep the test away from the user's Keychain and any live provider call.
            environment["DEEPSEEK_API_KEY"] = "test-placeholder"
            helper.environment = environment
            try helper.run()
            return helper
        }
        let server = try launchHelper()
        defer { if server.isRunning { server.terminate(); server.waitUntilExit() } }

        let model = AppModel(arguments: [])
        model.start(in: workspace)
        try await eventually("initial snapshot") { model.snapshot != nil }
        XCTAssertTrue(model.setupRequired)
        XCTAssertEqual(model.appearance, .system)

        var profile = Profile()
        profile.candidate.name = "Test Candidate"
        profile.targets.titles = ["Software Engineer"]
        profile.places.current_city = "Vancouver, British Columbia, Canada"
        let resume = String(repeating: "Fixture resume section.\n", count: 7_000)
        model.saveProfile(profile, resumeText: resume)
        try await eventually("profile acknowledgment") { model.profileSave == .saved }
        XCTAssertFalse(model.setupRequired)
        XCTAssertEqual(model.snapshot?.profile?.candidate.name, "Test Candidate")
        model.loadResume()
        try await eventually("resume reply") { model.resumeText?.trimmingCharacters(in: .newlines) == resume.trimmingCharacters(in: .newlines) }

        model.setAppearance(.dark)
        model.setShortcuts(scan: "cmd-shift-r", filter: "alt-cmd-f")
        try await eventually("merged settings snapshot") {
            model.snapshot?.settings["tint"] == .string("dark")
                && model.snapshot?.settings["shortcuts"] == .array([.string("cmd-shift-r"), .string("alt-cmd-f")])
        }

        XCTAssertTrue(model.inferenceAvailable)
        model.loadInferenceModels(InferenceSettings(provider: .custom), key: "")
        try await eventually("model discovery reply") {
            model.catalogStatus == .failed("Enter a valid API URL.")
        }
        model.checkInference(InferenceSettings(provider: .openAI, model: "fixture-model"), key: "")
        try await eventually("inference check reply") {
            model.inferenceCheck == .failed("Enter an API key.")
        }
        let inference = InferenceSettings(provider: .custom, baseURL: "http://localhost:11434/v1", model: "fixture-model")
        model.saveInference(inference, key: "")
        try await eventually("inference acknowledgment") {
            model.providerSave == .saved && model.snapshot?.inference == inference
        }

        let reopened = AppModel(arguments: [])
        reopened.start(in: workspace)
        try await eventually("saved settings on a fresh connection") {
            reopened.snapshot?.profile?.isComplete == true
                && reopened.appearance == .dark
                && reopened.scanShortcut == "cmd-shift-r"
                && reopened.filterShortcut == "alt-cmd-f"
                && reopened.snapshot?.inference == inference
        }

        reopened.setAppearance(.system)
        try await eventually("system appearance broadcast") {
            model.appearance == .system && model.snapshot?.settings["tint"] == .string("system")
        }

        let handoff = Task { try await model.prepareForUpdate() }
        defer { handoff.cancel() }
        try await eventually("old helper exits after draining") { !server.isRunning }
        try await handoff.value
        XCTAssertEqual(server.terminationStatus, 0)

        let replacement = try launchHelper()
        defer { if replacement.isRunning { replacement.terminate(); replacement.waitUntilExit() } }
        let updated = AppModel(arguments: [])
        updated.start(in: workspace)
        try await eventually("profile and settings on replacement helper") {
            updated.snapshot?.profile?.candidate.name == "Test Candidate"
                && updated.scanShortcut == "cmd-shift-r"
                && updated.snapshot?.inference == inference
        }
        XCTAssertNotEqual(model.connection, .connected)
    }

    @MainActor
    private func eventually(_ description: String, condition: () -> Bool) async throws {
        for _ in 0..<100 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw IntegrationFailure.timedOut(description)
    }

    private enum IntegrationFailure: Error {
        case timedOut(String)
    }
}
