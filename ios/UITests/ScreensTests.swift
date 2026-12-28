import XCTest

/// Walks through the app on the demo vault and keeps a picture of each screen.
final class ScreensTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = false
        app.launchArguments = ["--demo", "-AppleLanguages", "(ru)", "-AppleLocale", "ru_RU"]
    }

    private func snap(_ name: String) {
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    override func record(_ issue: XCTIssue) {
        snap("0-failed")
        super.record(issue)
    }

    func testFirstStart() {
        app.launchArguments[0] = "--fresh"
        app.launch()
        XCTAssertTrue(app.buttons["Войти через GitHub"].waitForExistence(timeout: 20))
        snap("1-first-start")
    }

    func testVault() {
        app.launch()
        XCTAssertTrue(app.staticTexts["GitHub"].waitForExistence(timeout: 60), app.debugDescription)
        snap("2-list")

        app.staticTexts["GitHub"].tap()
        XCTAssertTrue(app.staticTexts["Код 2FA"].waitForExistence(timeout: 10) || app.buttons.containing(.staticText, identifier: "Код 2FA").firstMatch.exists)
        app.buttons["Показать пароль"].tap()
        snap("3-entry")
        app.navigationBars.buttons["Пароли"].tap()

        app.buttons["Добавить"].tap()
        app.textFields["Название"].tap()
        app.textFields["Название"].typeText("New site")
        app.buttons["Придумать надёжный"].tap()
        snap("4-new")
        app.buttons["Сохранить"].tap()
        XCTAssertTrue(app.staticTexts["New site"].waitForExistence(timeout: 20))

        app.buttons["Настройки"].tap()
        XCTAssertTrue(app.staticTexts["Перенос из Apple Passwords"].waitForExistence(timeout: 10))
        snap("5-settings")
        app.swipeUp()
        app.buttons["Заблокировать сейчас"].tap()

        let master = app.secureTextFields["master"]
        XCTAssertTrue(master.waitForExistence(timeout: 10))
        snap("6-locked")
        master.tap()
        master.typeText("plum raven tiger ocean lamp\n")
        // the record saved before locking is still there
        XCTAssertTrue(app.staticTexts["New site"].waitForExistence(timeout: 30))
    }

    /// Safari asks Sandiq for a password: the page (form.html, served by the
    /// workflow on port 8765) says when the right one arrived.
    func testAutoFillInSafari() {
        app.launch()
        XCTAssertTrue(app.staticTexts["GitHub"].waitForExistence(timeout: 60), app.debugDescription)
        app.buttons["Настройки"].tap()
        let enable = app.buttons["Включить автозаполнение"]
        XCTAssertTrue(enable.waitForExistence(timeout: 10))
        enable.tap()
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        sleep(3)
        snap("7-turn-on")
        let alert = system.alerts.firstMatch
        if alert.waitForExistence(timeout: 5) { alert.buttons.element(boundBy: alert.buttons.count - 1).tap() }
        XCTAssertTrue(app.staticTexts["Включено"].waitForExistence(timeout: 20), app.debugDescription)
        sleep(2)

        let safari = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        safari.launch()
        safari.open(URL(string: "http://localhost:8765/form.html")!)
        let user = safari.webViews.textFields["user"]
        XCTAssertTrue(user.waitForExistence(timeout: 30), safari.debugDescription)
        user.tap()
        sleep(5)
        snap("8-suggestion")
        let suggestion = safari.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'local-user'")).firstMatch
        XCTAssertTrue(suggestion.waitForExistence(timeout: 10), safari.debugDescription)
        print("SUGGESTION", suggestion.debugDescription)
        suggestion.tap()
        let master = safari.secureTextFields["master"]
        XCTAssertTrue(master.waitForExistence(timeout: 30), safari.debugDescription)
        snap("9-unlock-in-safari")
        master.tap()
        master.typeText("plum raven tiger ocean lamp\n")
        XCTAssertTrue(safari.staticTexts["filled by Sandiq"].waitForExistence(timeout: 30), safari.debugDescription)
        snap("10-filled")
    }
}
