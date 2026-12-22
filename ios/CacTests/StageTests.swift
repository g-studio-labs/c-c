import Testing

@testable import Cac

struct StageTests {
    private let bob = Session.bob
    private let nothing = OrgsState.none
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
        #expect(Stage(Workspace.of(nothing.with(error: "Request failed")), opened: opened) == inside(.failed))
    }

    /// Atrapa: «sin organizaciones» un momento antes de que lleguen, también al reintentar.
    @Test
    func nothingIsSaidOfAWorkspaceThatIsStillLoading() {
        #expect(Stage(Workspace.of(nothing), opened: nil) == inside(.opening))
        #expect(Stage(Workspace.of(nothing), opened: 1) == inside(.opening))
        #expect(Stage(Workspace.of(nothing.with(loading: true)), opened: 2) == inside(.opening))
        #expect(Stage(Workspace.of(nothing), opened: 2) == ready(nothing))
    }

    /// Atrapa: el nombre de la organización esperando a todo lo demás, y una recarga fallida que vacía la pantalla.
    @Test
    func organizationsAlreadyHereAreShown() {
        let failedReload = harbor.with(error: "Request failed")
        #expect(Stage(Workspace.of(harbor), opened: nil) == ready(harbor))
        #expect(Stage(Workspace.of(failedReload), opened: 2) == ready(failedReload))
    }

    /// Atrapa: un espacio pintado para nadie, o para quien sigue con la contraseña que le puso otra persona.
    @Test
    func onlySomeoneWhoIsInGetsAWorkspace() {
        #expect(Stage(Workspace.of(harbor, session: nil, gate: .signIn), opened: 2) == .signIn)
        #expect(Stage(Workspace.of(harbor, session: bob, gate: .newPassword), opened: 2) == .newPassword)
    }

    private func inside(_ content: Stage.Content) -> Stage {
        .inside(Stage.Inside(visit: 2, session: bob, content: content))
    }

    private func ready(_ orgs: OrgsState) -> Stage {
        inside(.ready(Stage.Ready(orgs: orgs, tree: .none, myWork: .none)))
    }
}

extension OrgsState {
    fileprivate func with(loading: Bool = false, error: String? = nil) -> OrgsState {
        OrgsState(orgs: orgs, currentOrgId: currentOrgId, loading: loading, error: error)
    }
}
