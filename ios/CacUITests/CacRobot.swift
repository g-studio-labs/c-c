import XCTest

/// Lo que hace una persona con la app. Se guía por identificadores y por los
/// datos del servidor de mentira, nunca por los textos de la interfaz.
@MainActor
struct CacRobot {
    let app: XCUIApplication

    init() {
        app = XCUIApplication()
        app.launchEnvironment["CAC_URL"] = FakeServer.address
    }

    var username: XCUIElement { app.textFields["username"] }
    /// Por su sitio: SwiftUI no siempre pasa el identificador de una pestaña a la barra.
    var moreTab: XCUIElement { app.tabBars.buttons.element(boundBy: 1) }

    /// Una fila o una organización, por lo que dice el servidor de ella.
    func anything(saying words: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    /// El llavero sobrevive a reinstalar la app: puede haber alguien de otra vez.
    func launchWithNobodyIn() {
        app.launchEnvironment["CAC_URL"] = FakeServer.address
        app.launch()
        waitUntil(within: 20) { username.exists || moreTab.exists }
        if moreTab.exists { logOut() }
    }

    func signIn(as name: String) {
        XCTAssertTrue(username.waitForExistence(timeout: 10))
        username.tap()
        username.typeText(name)
        let password = app.secureTextFields["password"]
        password.tap()
        password.typeText("password-1\n")
        XCTAssertTrue(moreTab.waitForExistence(timeout: 10))
    }

    func logOut() {
        tap(moreTab)
        tap(app.buttons["log-out"])
        XCTAssertTrue(username.waitForExistence(timeout: 10))
    }

    var commentField: XCUIElement { app.textViews["comment"] }

    var commentText: String? {
        XCTAssertTrue(commentField.waitForExistence(timeout: 10))
        return commentField.value as? String
    }

    func write(_ words: String) {
        tap(commentField)
        commentField.typeText(words)
    }

    func comment(_ words: String) {
        write(words)
        tap(app.buttons["send"])
        // Se vacía cuando el servidor contesta que sí.
        waitUntil { commentField.value as? String == "" }
    }

    /// Lo que está más abajo no existe hasta que se llega. Desde la parte de
    /// arriba, que con el teclado puesto es la única que se ve.
    func scroll(to element: XCUIElement) {
        let list = app.collectionViews["task"]
        let from = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.42))
        for _ in 0..<25 where !element.exists {
            let to = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.12))
            from.press(forDuration: 0, thenDragTo: to, withVelocity: .fast, thenHoldForDuration: 0)
        }
        XCTAssertTrue(element.exists)
    }

    /// Desde el borde: la de debajo asoma antes de ser la que se ve.
    func swipeBack() {
        let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
        from.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)))
    }

    func goBack() { tap(app.navigationBars.buttons.firstMatch) }

    /// Después de entrar, iOS ofrece a veces guardar la contraseña y tapa la app.
    func tap(_ element: XCUIElement) {
        let decline = app.sheets.buttons.firstMatch
        waitUntil { decline.exists || (element.exists && element.isHittable) }
        if decline.exists {
            decline.tap()
            waitUntil { element.exists && element.isHittable }
        }
        element.tap()
    }

    private func waitUntil(within seconds: TimeInterval = 10, _ condition: @escaping @MainActor () -> Bool) {
        let met = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in MainActor.assumeIsolated(condition) }, object: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [met], timeout: seconds), .completed)
    }
}
