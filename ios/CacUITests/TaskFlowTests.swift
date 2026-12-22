import XCTest

@MainActor
final class TaskFlowTests: XCTestCase {
    private let robot = CacRobot()

    override func setUp() async throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        try await FakeServer.set(mode: "ok")
    }

    /// Atrapa: una tarea que no se abre o se queda cargando, un comentario que
    /// no llega, una lista que al volver perdió la búsqueda, y lo que Ana dejó a
    /// medias perdido al salir o en la caja de otra persona.
    func testATaskIsReadAndCommentedAndWhatWasLeftHalfWrittenWaitsForWhoWroteIt() {
        let sought = robot.anything(saying: "Ship the sign-in screen")
        let other = robot.anything(saying: "Renew the certificate")
        let search = robot.app.searchFields.firstMatch
        robot.launchWithNobodyIn()
        robot.signIn(as: "ana")
        robot.tap(search)
        search.typeText("sign-in\n")
        XCTAssertTrue(other.waitForNonExistence(timeout: 10))

        robot.tap(sought)
        XCTAssertTrue(robot.anything(saying: "demo-12").waitForExistence(timeout: 10))
        let words = "Seen on a phone \(UUID().uuidString.prefix(6))"
        robot.comment(words)
        robot.scroll(to: robot.anything(saying: words))

        robot.write("half written")
        robot.goBack()
        XCTAssertTrue(sought.waitForExistence(timeout: 10))
        XCTAssertFalse(other.exists)

        robot.logOut()
        robot.signIn(as: "bob")
        robot.tap(robot.anything(saying: "Order oak"))
        XCTAssertEqual(robot.commentText, "")
        robot.goBack()

        robot.logOut()
        robot.signIn(as: "ana")
        robot.tap(sought)
        XCTAssertEqual(robot.commentText, "half written")
        robot.write(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 12))
    }

    /// Atrapa: quedarse leyendo una tarea que ya no existe, que borrar la de
    /// encima cierre también la de debajo, o que al volver con el dedo la de
    /// debajo no se pueda comentar porque nadie la abrió otra vez.
    func testATaskDeletedWhileReadingItGivesWayToTheOneBelow() async throws {
        robot.launchWithNobodyIn()
        robot.signIn(as: "ana")
        robot.tap(robot.anything(saying: "Check the contrast of the dark theme"))
        robot.tap(robot.app.buttons["parent"])
        XCTAssertTrue(robot.anything(saying: "demo-14").waitForExistence(timeout: 10))

        robot.swipeBack()
        XCTAssertTrue(robot.anything(saying: "demo-17").waitForExistence(timeout: 10))
        XCTAssertTrue(robot.commentField.waitForExistence(timeout: 10))
        robot.tap(robot.app.buttons["parent"])
        XCTAssertTrue(robot.anything(saying: "demo-14").waitForExistence(timeout: 10))

        try await FakeServer.tell("delete", "t14")
        XCTAssertTrue(robot.anything(saying: "demo-17").waitForExistence(timeout: 10))
        XCTAssertTrue(robot.commentField.waitForExistence(timeout: 10))

        try await FakeServer.tell("delete", "t17")
        XCTAssertTrue(robot.moreTab.waitForExistence(timeout: 10))
    }
}
