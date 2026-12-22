import XCTest

@MainActor
final class SessionFlowTests: XCTestCase {
    private let robot = CacRobot()

    override func setUp() async throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        try await FakeServer.set(mode: "ok")
    }

    /// Atrapa: una sesión que se pierde al cerrar la app, y lo de Ana a la vista
    /// de Bob, también mientras lo de Bob todavía está llegando.
    ///
    /// Sin el `.id(inside.visit)` de `RootView` sigue pasando: entre dos visitas
    /// siempre se pinta la puerta, y con eso ya se va lo que recordaban las
    /// pantallas. Está para el día en que no se pinte. Tampoco se nota aquí que
    /// las pantallas compartan un `WorkReader`: lo de Ana dura lo que tarda la
    /// primera lectura, menos de lo que XCUITest alcanza a mirar.
    func testASessionOutlivesTheAppAndNothingOfItReachesTheNextPerson() async throws {
        let ofAna = robot.anything(saying: "Ship the sign-in screen")
        robot.launchWithNobodyIn()
        robot.signIn(as: "ana")
        XCTAssertTrue(ofAna.waitForExistence(timeout: 10))

        robot.app.terminate()
        robot.app.launch()
        XCTAssertTrue(ofAna.waitForExistence(timeout: 20))

        robot.logOut()
        XCTAssertEqual(robot.username.value as? String ?? "", "")
        try await FakeServer.set(mode: "slow")
        robot.signIn(as: "bob")
        XCTAssertFalse(ofAna.exists)
        XCTAssertFalse(robot.anything(saying: "Demo Org").exists)
        XCTAssertTrue(robot.anything(saying: "Order oak").waitForExistence(timeout: 30))
        XCTAssertFalse(ofAna.exists)
        XCTAssertFalse(robot.anything(saying: "Demo Org").exists)
        try await FakeServer.set(mode: "ok")
    }

    /// Atrapa: una app en segundo plano que sigue conectada, o que al volver se
    /// queda sin enterarse de nada.
    func testTheStreamIsOpenOnlyWhileTheAppIsInView() async throws {
        robot.launchWithNobodyIn()
        robot.signIn(as: "ana")
        try await FakeServer.waitForStreams(1)

        XCUIDevice.shared.press(.home)
        try await FakeServer.waitForStreams(0)

        robot.app.activate()
        try await FakeServer.waitForStreams(1)
    }

    /// Atrapa: una búsqueda que se escribe y no cambia la lista, o que no se va al borrarla.
    func testASearchNarrowsTheListUntilItIsCleared() {
        let sought = robot.anything(saying: "Renew the certificate")
        let other = robot.anything(saying: "Ship the sign-in screen")
        robot.launchWithNobodyIn()
        robot.signIn(as: "ana")
        XCTAssertTrue(other.waitForExistence(timeout: 10))

        let search = robot.app.searchFields.firstMatch
        robot.tap(search)
        search.typeText("certif")
        XCTAssertTrue(other.waitForNonExistence(timeout: 10))
        XCTAssertTrue(sought.exists)

        search.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 6))
        XCTAssertTrue(other.waitForExistence(timeout: 10))
    }
}
