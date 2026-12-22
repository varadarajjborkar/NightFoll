import CoreGraphics
import XCTest
@testable import NFExecCore

final class HostWindowsTests: XCTestCase {
    private let parents: [pid_t: pid_t] = [50: 40, 40: 30, 30: 20, 20: 1]
    private func find(_ bundles: [pid_t: String], inherited: String? = nil) -> pid_t? {
        HostWindows.find(from: 50, parent: { self.parents[$0] }, bundle: { bundles[$0] },
                         inherited: inherited, running: { _ in 77 })
    }

    func testTheTerminalOnTheParentChainIsTheHost() {
        XCTAssertEqual(find([20: "com.apple.Terminal"]), 20)
        XCTAssertEqual(find([30: "com.googlecode.iterm2"]), 30)
    }

    func testAnEditorIsNotHidden() {
        XCTAssertNil(find([20: "com.microsoft.VSCode"], inherited: "com.microsoft.VSCode"))
    }

    func testAMultiplexerIsFoundByTheEnvironment() {
        XCTAssertEqual(find([:], inherited: "com.mitchellh.ghostty"), 77)
    }

    func testWhatLiesUnderTheTerminalIsFoundOnlyWhereItCovers() {
        func window(_ id: CGWindowID, _ pid: pid_t, _ r: CGRect) -> WindowInfo {
            WindowInfo(id: id, pid: pid, app: "a", title: "", bounds: r, onScreen: true, layer: 0)
        }
        let list = [window(1, 20, CGRect(x: 0, y: 0, width: 500, height: 500)),
                    window(2, 60, CGRect(x: 0, y: 0, width: 900, height: 900))]
        XCTAssertEqual(HostWindows.underneath(point: CGPoint(x: 100, y: 100), host: 20, windows: list), 60)
        XCTAssertNil(HostWindows.underneath(point: CGPoint(x: 700, y: 700), host: 20, windows: list))
        XCTAssertNil(HostWindows.underneath(point: CGPoint(x: 100, y: 100), host: 20, windows: [list[0]]))
    }
}
