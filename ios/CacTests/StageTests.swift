import Testing

@testable import Cac

struct StageTests {
    private let bob = Session(
        id: "u2", username: "bob", name: nil, email: nil, superadmin: false, mustChangePassword: false, scopes: [], locale: nil)
    private let nothing = OrgsState(orgs: [], currentOrgId: nil, loading: false, error: nil)
    private let harbor = OrgsState(
        orgs: [
            Organization(
                id: "o2", name: "Harbor", slug: "harbor", role: "member", memberCount: 1, createdAt: "2026-06-09T12:00:00Z",
                domain: nil, defaultInviteRole: nil, clientsSeeOnlyTheirSpace: false, guestsCanUseDevTools: false,
                doneNeedsSubtasksDone: false, timezone: "")
        ],
        currentOrgId: "o2", loading: false, error: nil)

    /// Atrapa: una carga fallida enseñada como «no tienes organizaciones», que es lo que se dice de una vacía.
    @Test(arguments: [2, nil] as [UInt64?])
    func organizationsThatFailedAreAFailureAndNotAnEmptyWorkspace(opened: UInt64?) {
        #expect(Stage(workspace(nothing.with(error: "Request failed")), opened: opened) == inside(.failed))
    }

    /// Atrapa: «sin organizaciones» un momento antes de que lleguen, también al reintentar.
    @Test
    func nothingIsSaidOfAWorkspaceThatIsStillLoading() {
        #expect(Stage(workspace(nothing), opened: nil) == inside(.opening))
        #expect(Stage(workspace(nothing), opened: 1) == inside(.opening))
        #expect(Stage(workspace(nothing.with(loading: true)), opened: 2) == inside(.opening))
        #expect(Stage(workspace(nothing), opened: 2) == ready(nothing))
    }

    /// Atrapa: el nombre de la organización esperando a todo lo demás, y una recarga fallida que vacía la pantalla.
    @Test
    func organizationsAlreadyHereAreShown() {
        let failedReload = harbor.with(error: "Request failed")
        #expect(Stage(workspace(harbor), opened: nil) == ready(harbor))
        #expect(Stage(workspace(failedReload), opened: 2) == ready(failedReload))
    }

    /// Atrapa: un espacio pintado para nadie, o para quien sigue con la contraseña que le puso otra persona.
    @Test
    func onlySomeoneWhoIsInGetsAWorkspace() {
        #expect(Stage(workspace(harbor, session: nil, gate: .signIn), opened: 2) == .signIn)
        #expect(Stage(workspace(harbor, session: bob, gate: .newPassword), opened: 2) == .newPassword)
    }

    private let tree = TreeState(spaces: [], orgId: nil, loading: false, error: nil, docMarks: [:], decided: [:])
    private let work = MyWorkState(
        lens: .assigned, scope: nil, orgId: nil, includeClosed: false, tasks: [], loading: false, error: nil, loadedKey: nil,
        brief: nil)

    private func workspace(_ orgs: OrgsState) -> Workspace {
        workspace(orgs, session: bob, gate: .open)
    }

    private func workspace(_ orgs: OrgsState, session: Session?, gate: Gate) -> Workspace {
        Workspace(
            visit: 2, gate: gate, session: session, orgs: orgs, tree: tree, myWork: work,
            connection: ConnectionState(status: .open, detail: nil, lasting: false, failures: 0, lastError: nil))
    }

    private func inside(_ content: Stage.Content) -> Stage {
        .inside(Stage.Inside(visit: 2, session: bob, content: content))
    }

    private func ready(_ orgs: OrgsState) -> Stage {
        inside(.ready(Stage.Ready(orgs: orgs, tree: tree, myWork: work)))
    }
}

extension OrgsState {
    fileprivate func with(loading: Bool = false, error: String? = nil) -> OrgsState {
        OrgsState(orgs: orgs, currentOrgId: currentOrgId, loading: loading, error: error)
    }
}
