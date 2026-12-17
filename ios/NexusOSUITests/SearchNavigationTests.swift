// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import XCTest

/// Opening a game from Search must show that game's page in the Search tab, never
/// another tab. Runs in demo mode (made-up games, no account).
final class SearchNavigationTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(tab: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-demo", "YES", "-demoTab", tab]
        app.launch()
        return app
    }

    private func element(_ app: XCUIApplication, labelled text: String) -> XCUIElement {
        app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", text))
            .firstMatch
    }

    private func waitHittable(_ element: XCUIElement, _ timeout: TimeInterval = 15) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if element.exists && element.isHittable { return true }
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        }
        return false
    }

    private func expectGamePage(_ app: XCUIApplication, _ name: String, file: StaticString = #filePath,
                                line: UInt = #line) {
        let page = app.descendants(matching: .any)["gameDetail"]
        let opened = page.waitForExistence(timeout: 6)
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "after opening \(name)"
        shot.lifetime = .keepAlways
        add(shot)
        if !opened { print(app.debugDescription) }
        XCTAssertTrue(opened && page.isHittable, "\(name)'s page did not open", file: file, line: line)
        let social = app.descendants(matching: .any)["socialView"]
        XCTAssertFalse(social.exists && social.isHittable,
                       "Opening \(name) switched to the Social tab", file: file, line: line)
    }

    /// The reported path: Search, a genre, then a game.
    func testGenreThenGameOpensGamePage() {
        let app = launch(tab: "search")
        let genre = app.buttons["Racing & flying"]
        XCTAssertTrue(waitHittable(genre), "Racing & flying genre not shown")
        genre.tap()
        let game = element(app, labelled: "Neon Drift")
        XCTAssertTrue(waitHittable(game), "Neon Drift not in the results")
        game.tap()
        expectGamePage(app, "Neon Drift")
    }

    /// Typing a search, then opening a result.
    func testTypedSearchOpensGamePage() {
        let app = launch(tab: "search")
        let field = app.searchFields.firstMatch
        XCTAssertTrue(waitHittable(field), "Search field not shown")
        field.tap()
        field.typeText("Hollow")
        let game = element(app, labelled: "Hollow Crown")
        XCTAssertTrue(waitHittable(game), "Hollow Crown not in the results")
        game.tap()
        expectGamePage(app, "Hollow Crown")
    }

    /// Another genre, to check it isn't one category only.
    func testOtherGenreOpensGamePage() {
        let app = launch(tab: "search")
        let genre = app.buttons["Strategy"]
        XCTAssertTrue(waitHittable(genre), "Strategy genre not shown")
        genre.tap()
        let game = element(app, labelled: "Pocket Kingdoms")
        XCTAssertTrue(waitHittable(game), "Pocket Kingdoms not in the results")
        game.tap()
        expectGamePage(app, "Pocket Kingdoms")
    }
}
