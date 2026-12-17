import XCTest
@testable import Kangaroo

final class ProfileCatalogTests: XCTestCase {
    func testCurrentCityResolvesToAnExactGazetteerRow() throws {
        let catalog = try XCTUnwrap(ProfileCatalog.bundled)
        let britishColumbia = try XCTUnwrap(catalog.searchCities("Richmond BC").first)
        let virginia = try XCTUnwrap(catalog.searchCities("Richmond VA").first)
        XCTAssertEqual(britishColumbia.id, "richmond|CA|02")
        XCTAssertEqual(virginia.id, "richmond|US|VA")
        XCTAssertEqual(britishColumbia.place.search_location, "Richmond, British Columbia")
        XCTAssertEqual(britishColumbia.place.cities, ["richmond"])
        XCTAssertEqual(virginia.place.country, "usa")
        XCTAssertTrue(catalog.searchCities("Greater Vancouver").isEmpty)
        XCTAssertTrue(catalog.searchCities("Quebec Quebec").contains { $0.id == "québec|CA|10" })
    }

    func testRoleCatalogMatchesTheWizardKindAndAreaStructure() throws {
        let catalog = try XCTUnwrap(ProfileCatalog.bundled)
        let kinds = Set(catalog.roles.kinds.map(\.key))
        XCTAssertEqual(kinds.count, catalog.roles.kinds.count)
        XCTAssertTrue(catalog.roles.families.allSatisfy { kinds.contains($0.kind) })
        XCTAssertTrue(catalog.roles.families.contains { $0.kind == "swe" && $0.key == "software" })
        XCTAssertTrue(catalog.roles.families.contains { $0.kind == "swe" && $0.key == "machine_learning" })
    }
}
