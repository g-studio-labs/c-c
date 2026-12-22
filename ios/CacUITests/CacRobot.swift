import XCTest

/// Lo que hace una persona con la app. Se guía por identificadores y por los
/// datos del servidor de mentira, nunca por los textos de la interfaz.
@MainActor
struct CacRobot {
    let app = XCUIApplication()

    var username: XCUIElement { app.textFields["username"] }
    /// Por su sitio: SwiftUI no siempre pasa el identificador de una pestaña a la barra.
    var accountTab: XCUIElement { app.tabBars.buttons.element(boundBy: 1) }

    /// Una fila o una organización, por lo que dice el servidor de ella.
    func anything(saying words: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    /// El llavero sobrevive a reinstalar la app: puede haber alguien de otra vez.
    func launchWithNobodyIn() {
        app.launch()
        let shown = XCTWaiter().wait(for: [exists(username, or: accountTab)], timeout: 20)
        XCTAssertEqual(shown, .completed)
        if accountTab.exists { logOut() }
    }

    func signIn(as name: String) {
        XCTAssertTrue(username.waitForExistence(timeout: 10))
        username.tap()
        username.typeText(name)
        let password = app.secureTextFields["password"]
        password.tap()
        password.typeText("password-1\n")
        XCTAssertTrue(accountTab.waitForExistence(timeout: 10))
    }

    func logOut() {
        accountTab.tap()
        let button = app.buttons["log-out"]
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        button.tap()
        XCTAssertTrue(username.waitForExistence(timeout: 10))
    }

    private func exists(_ one: XCUIElement, or other: XCUIElement) -> XCTestExpectation {
        XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in MainActor.assumeIsolated { one.exists || other.exists } }, object: nil)
    }
}
