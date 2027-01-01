import XCTest

/// Walks through the app on the demo vault and keeps a picture of each screen.
final class ScreensTests: XCTestCase {
    private let app = XCUIApplication()
    /// Demo.password
    private let phrase = "plum raven tiger ocean lamp"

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

    private func unlock(_ screen: XCUIApplication, hidden: Bool) {
        let show = screen.buttons["Показать пароль"]
        if hidden {
            screen.secureTextFields["master"].tap()
            screen.secureTextFields["master"].typeText(phrase)
        }
        show.tap()
        let master = screen.textFields["master"]
        master.tap()
        if !hidden { master.typeText(phrase) }
        XCTAssertEqual(master.value as? String, phrase)
        master.typeText("\n")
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
        XCTAssertTrue(app.staticTexts["GitHub"].waitForExistence(timeout: 60))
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

        XCTAssertTrue(app.secureTextFields["master"].waitForExistence(timeout: 10))
        snap("6-locked")
        // the app runs in Russian here: the test cannot type Latin letters hidden
        unlock(app, hidden: false)
        // the record saved before locking is still there
        XCTAssertTrue(app.staticTexts["New site"].waitForExistence(timeout: 30))
    }

    /// Safari asks Sandiq for a password: the page (form.html, served by the
    /// workflow on port 8765) says when the right one arrived.
    func testAutoFillInSafari() {
        app.launch()
        XCTAssertTrue(app.staticTexts["GitHub"].waitForExistence(timeout: 60))
        app.buttons["Настройки"].tap()
        let on = app.staticTexts["Включено"]
        // a second try of the test finds it already on
        if !on.waitForExistence(timeout: 5) {
            app.buttons["Включить автозаполнение"].tap()
            let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            sleep(3)
            snap("7-turn-on")
            let alert = system.alerts.firstMatch
            if alert.waitForExistence(timeout: 5) { alert.buttons.element(boundBy: alert.buttons.count - 1).tap() }
            XCTAssertTrue(on.waitForExistence(timeout: 20))
        }
        sleep(2)

        let safari = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        safari.launch()
        safari.open(URL(string: "http://localhost:8765/form.html")!)
        let user = safari.webViews.textFields["user"]
        XCTAssertTrue(user.waitForExistence(timeout: 30))
        // Safari's tip about its menu
        let tip = safari.buttons["Close"]
        if tip.waitForExistence(timeout: 5) { tip.tap() }
        user.tap()
        sleep(5)
        snap("8-suggestion")
        // Safari shows the login above the keyboard or in a sheet with a button
        let sheet = safari.buttons["Fill Password"]
        if sheet.exists {
            sheet.tap()
        } else {
            let suggestion = safari.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'local-user'")).firstMatch
            XCTAssertTrue(suggestion.waitForExistence(timeout: 10))
            suggestion.tap()
        }
        XCTAssertTrue(safari.secureTextFields["master"].waitForExistence(timeout: 30))
        snap("9-unlock-in-safari")
        unlock(safari, hidden: true)
        XCTAssertTrue(safari.staticTexts["filled by Sandiq"].waitForExistence(timeout: 30))
        snap("10-filled")
    }
}
