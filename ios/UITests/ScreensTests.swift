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

    func testFirstStart() {
        app.launchArguments.removeAll { $0 == "--demo" }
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

        let master = app.secureTextFields["master"]
        XCTAssertTrue(master.waitForExistence(timeout: 10))
        snap("6-locked")
        master.tap()
        master.typeText("demo\n")
        // the record saved before locking is still there
        XCTAssertTrue(app.staticTexts["New site"].waitForExistence(timeout: 30))
    }
}
