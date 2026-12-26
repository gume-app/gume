import XCTest

/// The whole way a person goes, on a real video: bring it in from Photos,
/// cut it, write on it, and export it back. The device needs one video in its
/// Photos (see .github/workflows/ios.yml).
final class EditTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launchEnvironment = ["GUME_MEASURE": "1"]
    }

    func testAVideoIsCutAndExported() {
        app.launch()
        find("new-project").tap()
        keep("1-empty")
        find("add-first").tap()
        pickTheVideo()

        let clips = all("clip")
        wait(180, "the video is on the timeline") { clips.count == 1 }
        keep("2-imported")

        let start = time
        find("play").tap()
        Thread.sleep(forTimeInterval: 4)
        find("play").tap()
        XCTAssertNotEqual(time, start, "it played")
        keep("3-played")

        let whole = length
        clips.firstMatch.tap()
        find("split").tap()
        wait(10, "the clip was split") { clips.count == 2 }
        find("delete").tap()
        wait(10, "a part was deleted") { clips.count == 1 && self.length != whole }

        // To the very end, where the sound ends by itself.
        find("play").tap()
        wait(60, "it began") { self.find("play").label == "Pause" }
        wait(120, "it played to the end") { self.find("play").label == "Play" }
        Thread.sleep(forTimeInterval: 2)
        XCTAssertEqual(app.state, .runningForeground, "it is still open after the end")

        app.buttons["Text"].firstMatch.tap()
        let words = find("words")
        words.tap()
        words.typeText("Gume ")
        keep("4-text")
        find("panel-done").tap()

        XCUIDevice.shared.orientation = .landscapeLeft
        XCTAssertTrue(find("export").isHittable, "it can be used on its side")
        keep("5-landscape")
        XCUIDevice.shared.orientation = .portrait

        find("export").tap()
        keep("6-export")
        let startExport = find("start-export")
        startExport.tap()
        XCTAssertTrue(isSaved(within: 480), "it was exported and saved to Photos")
        keep("7-exported")

        // Saved by itself, it is there after the app is closed.
        find("panel-done").tap()
        find("back").tap()
        XCTAssertTrue(find("new-project").exists)
        app.terminate()
        app.launch()
        keep("8-projects")
        XCTAssertGreaterThan(app.buttons.count, 2, "the project is on the home screen")
    }

    // MARK: Ways

    private func all(_ name: String) -> XCUIElementQuery {
        app.descendants(matching: .any).matching(identifier: name)
    }

    private func find(_ name: String) -> XCUIElement {
        let element = all(name).firstMatch
        XCTAssertTrue(element.waitForExistence(timeout: 60), "\(name) is on screen")
        return element
    }

    private var time: String { find("time").label }
    /// "0:01.3 / 0:12.0": what is after the bar.
    private var length: String { time.components(separatedBy: "/").last ?? "" }

    private func wait(_ seconds: Double, _ what: String, until isTrue: @escaping () -> Bool) {
        let expected = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in isTrue() }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [expected], timeout: seconds), .completed, what)
    }

    private func pickTheVideo() {
        // The picker is another program, shown inside the app.
        let video = app.scrollViews.images.matching(NSPredicate(format: "label CONTAINS[c] 'video'")).firstMatch
        if !video.waitForExistence(timeout: 40) { print(app.debugDescription) }
        keep("0-picker")
        XCTAssertTrue(video.exists, "the video is in the picker")
        // What is in the picker says it can't be tapped: a point on it can.
        press(video.frame)
        // The button that confirms has another name in each iOS: it is always
        // the one furthest right in the picker's bars. An iPad with iOS 27 has
        // two, and the first only has the button that closes.
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 10), "the picker has a bar")
        let buttons = app.navigationBars.buttons.allElementsBoundByIndex.map(\.frame)
        print("The picker's buttons: \(buttons)")
        guard let confirm = buttons.max(by: { $0.maxX < $1.maxX }) else { return XCTFail("the picker can be confirmed") }
        press(confirm)
        keep("1-picked")
    }

    private func press(_ frame: CGRect) {
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY)).tap()
    }

    /// Photos asks when the export ends, which on a slow machine is minutes
    /// away: it is answered whenever it comes.
    private func isSaved(within seconds: Double) -> Bool {
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let allow = system.alerts.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Allow' OR label BEGINSWITH 'Permitir'")).firstMatch
        let done = all("export-done").firstMatch
        let end = Date(timeIntervalSinceNow: seconds)
        while Date() < end {
            if allow.exists {
                XCTAssertFalse(all("start-export").firstMatch.exists, "it can't be exported twice while Photos asks")
                keep("6-asking")
                allow.tap()
            }
            if done.waitForExistence(timeout: 3) { return true }
        }
        return false
    }

    private func keep(_ name: String) {
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }
}
