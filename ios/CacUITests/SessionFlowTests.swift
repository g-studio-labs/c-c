import XCTest

@MainActor
final class SessionFlowTests: XCTestCase {
    private let robot = CacRobot()

    override func setUp() async throws {
        continueAfterFailure = false
        try await FakeServer.set(mode: "ok")
    }

    /// Atrapa: una sesión que se pierde al cerrar la app, y lo de Ana a la vista
    /// de Bob, también mientras lo de Bob todavía está llegando.
    func testASessionOutlivesTheAppAndNothingOfItReachesTheNextPerson() async throws {
        let ofAna = robot.anything(saying: "Ship the sign-in screen")
        robot.launchWithNobodyIn()
        robot.signIn(as: "ana")
        XCTAssertTrue(ofAna.waitForExistence(timeout: 10))

        robot.app.terminate()
        robot.app.launch()
        XCTAssertTrue(ofAna.waitForExistence(timeout: 20))

        robot.logOut()
        XCTAssertEqual(robot.username.value as? String, robot.username.placeholderValue)
        try await FakeServer.set(mode: "slow")
        robot.signIn(as: "bob")
        XCTAssertFalse(ofAna.exists)
        XCTAssertFalse(robot.anything(saying: "Demo Org").exists)
        XCTAssertTrue(robot.anything(saying: "Order oak").waitForExistence(timeout: 30))
        XCTAssertFalse(ofAna.exists)
        XCTAssertFalse(robot.anything(saying: "Demo Org").exists)
        try await FakeServer.set(mode: "ok")
    }
}
