import Foundation
import XCTest
@testable import NFExecCore

final class PlaceTests: XCTestCase {
    private func item(_ name: String, _ place: Place = .dock) -> PlaceItem {
        PlaceItem(name: name, kind: "app", place: place, target: .app(URL(fileURLWithPath: "/Applications/\(name).app")))
    }

    func testRefsNameAnItemAndWhatToDo() {
        XCTAssertEqual(PlaceStore.parse("p12")?.number, 12)
        XCTAssertEqual(PlaceStore.parse("p12")?.action, "open")
        XCTAssertEqual(PlaceStore.parse("p12:windows")?.action, "windows")
        for r in ["e12", "p", "page", "p12:delete", "p0", "p1:open:x"] { XCTAssertNil(PlaceStore.parse(r), r) }
        let ref = PlaceStore.shared.add(item("Notes"))
        XCTAssertEqual(PlaceStore.shared.get(ref + ":windows")?.name, "Notes")
    }

    func testAnItemIsFoundByItsNameOrPartOfIt() {
        let all = ["Notes", "YouTube Music", "Music", "App Store", "budget.xlsx"].map { item($0) }
        XCTAssertEqual(PlaceKit.find("youtube music", in: all, limit: 3).first?.0.name, "YouTube Music")
        XCTAssertEqual(PlaceKit.find("you tube music", in: all, limit: 3).first?.0.name, "YouTube Music")
        XCTAssertEqual(PlaceKit.find("music", in: all, limit: 3).first?.0.name, "Music")
        XCTAssertEqual(PlaceKit.find("budget", in: all, limit: 3).first?.0.name, "budget.xlsx")
        XCTAssertTrue(PlaceKit.find("calendar", in: all, limit: 3).isEmpty)
    }

    func testOnlyAppsAUserCouldMeanAreTakenFromSpotlight() {
        let home = "/Users/sam"
        for p in ["/Applications/Notes.app", "/Users/sam/Applications/Chromium Apps.localized/YouTube Music.app", "/Users/sam/Games/Quake.app"] {
            XCTAssertTrue(Spotlight.isUserApp(p, home: home), p)
        }
        for p in ["/System/Library/CoreServices/Dock.app", "/Applications/Helium.app/Contents/Helper.app", "/Users/sam/Library/X.app",
                  "/Users/sam/code/build/Demo.app", "/Users/sam/.Trash/Old.app", "/Users/sam/notes.txt"] {
            XCTAssertFalse(Spotlight.isUserApp(p, home: home), p)
        }
    }

    func testPlacesAreReadByTheNamesTheyAreAskedFor() {
        XCTAssertEqual(Place.parse("menu_bar"), .menuBar)
        XCTAssertEqual(Place.parse("Menu Bar"), .menuBar)
        XCTAssertNil(Place.parse("kitchen"))
    }
}
