// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import XCTest

/// Opening a game from Search must show that game's page in the Search tab, never
/// another tab. Runs in demo mode (made-up games, no account).
final class SearchNavigationTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(tab: String, legacy: Bool = false) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-demo", "YES", "-demoTab", tab]
        if legacy { app.launchArguments += ["-legacySearchTab", "YES"] }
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

    /// Taps the Search tab in the tab bar (or the iPad's bar), as a person would.
    private func openSearchTab(_ app: XCUIApplication) -> Bool {
        let inTabBar = app.tabBars.buttons["Search"]
        let tab = inTabBar.exists ? inTabBar : app.buttons["Search"].firstMatch
        guard waitHittable(tab) else { print(app.debugDescription); return false }
        print("RESULT tapping \(inTabBar.exists ? "tab bar" : "other") Search: \(tab.debugDescription.prefix(300))")
        tab.tap()
        return true
    }

    /// True when the game page is showing and the Social tab is not.
    private func gamePageShown(_ app: XCUIApplication, _ name: String) -> Bool {
        let page = app.descendants(matching: .any)["gameDetail"]
        let opened = page.waitForExistence(timeout: 6) && page.isHittable
        let social = app.descendants(matching: .any)["socialView"]
        let onSocial = social.exists && social.isHittable
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "after opening \(name)"
        shot.lifetime = .keepAlways
        add(shot)
        print("RESULT \(name): page \(opened ? "shown" : "not shown"), Social \(onSocial ? "shown" : "not shown")")
        if !opened || onSocial { print(app.debugDescription) }
        return opened && !onSocial
    }

    /// Search tab, a genre, then a game. Returns whether its page opened.
    private func genreThenGame(_ app: XCUIApplication, genre: String, game: String) -> Bool {
        let button = app.buttons[genre]
        if !waitHittable(button) { print(app.debugDescription) }
        XCTAssertTrue(button.exists && button.isHittable, "\(genre) genre not shown")
        button.tap()
        let poster = element(app, labelled: game)
        XCTAssertTrue(waitHittable(poster), "\(game) not in the results")
        poster.tap()
        return gamePageShown(app, game)
    }

    /// The reported path: from Social, the Search tab, a genre, then a game.
    func testFromSocialGenreThenGameOpensGamePage() {
        let app = launch(tab: "social")
        XCTAssertTrue(openSearchTab(app), "Search tab not found")
        XCTAssertTrue(genreThenGame(app, genre: "Racing & flying", game: "Neon Drift"))
    }

    /// The same from Home, with another genre.
    func testFromHomeGenreThenGameOpensGamePage() {
        let app = launch(tab: "home")
        XCTAssertTrue(openSearchTab(app), "Search tab not found")
        XCTAssertTrue(genreThenGame(app, genre: "Strategy", game: "Pocket Kingdoms"))
    }

    /// Typing a search, then opening a result.
    func testTypedSearchOpensGamePage() {
        let app = launch(tab: "home")
        XCTAssertTrue(openSearchTab(app), "Search tab not found")
        let field = app.searchFields.firstMatch
        if !waitHittable(field) { print(app.debugDescription) }
        XCTAssertTrue(field.exists && field.isHittable, "Search field not shown")
        field.tap()
        field.typeText("Hollow")
        let game = element(app, labelled: "Hollow Crown")
        XCTAssertTrue(waitHittable(game), "Hollow Crown not in the results")
        game.tap()
        XCTAssertTrue(gamePageShown(app, "Hollow Crown"))
    }

    /// The old system search tab, for comparison only: logs what happens, never fails.
    func testLegacySearchTabForComparison() {
        let app = launch(tab: "social", legacy: true)
        guard openSearchTab(app) else { return print("RESULT legacy: Search tab not found") }
        let button = app.buttons["Racing & flying"]
        guard waitHittable(button) else { return print("RESULT legacy: genre not shown") }
        button.tap()
        let poster = element(app, labelled: "Neon Drift")
        guard waitHittable(poster) else { return print("RESULT legacy: game not shown") }
        poster.tap()
        print("RESULT legacy: \(gamePageShown(app, "Neon Drift (old search tab)") ? "page opened" : "page did NOT open")")
    }
}
