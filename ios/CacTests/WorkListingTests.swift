import Testing

@testable import Cac

struct WorkListingTests {
    private let nothing = WorkContent(groups: [], emptyReason: "why")

    /// Atrapa: una búsqueda sin resultados contada como «no tienes trabajo».
    @Test
    func aSearchWithoutResultsIsNotAnEmptyList() {
        let work = MyWorkState.none.with(tasks: [.any], loadedKey: "k")
        #expect(WorkListing(nothing, of: .with(work), query: "zzz") == .noMatch)
        #expect(WorkListing(nothing, of: .with(work), query: "  ") == .empty(reason: "why"))
    }

    /// Atrapa: buscar en una lista vacía o que falló, y que eche la culpa a la búsqueda.
    @Test
    func aSearchDoesNotHideWhyThereIsNothing() {
        #expect(WorkListing(nothing, of: .with(.none.with(loadedKey: "k")), query: "zzz") == .empty(reason: "why"))
        #expect(WorkListing(nothing, of: .with(.none.with(error: "500", loadedKey: "k")), query: "zzz") == .failed(reason: "why"))
    }

    /// Atrapa: «no hay nada» un momento antes de que llegue la lista.
    @Test
    func nothingIsSaidOfAListThatIsStillLoading() {
        #expect(WorkListing(nil, of: .with(.none.with(loadedKey: "k")), query: "") == .loading)
        #expect(WorkListing(nothing, of: .with(.none), query: "") == .loading)
        #expect(WorkListing(nothing, of: .with(.none.with(loading: true, loadedKey: "k")), query: "") == .loading)
    }

    /// Atrapa: a quien no es de ninguna organización, una carga que no acaba nunca.
    @Test
    func whoHasNoOrganizationIsToldSo() {
        #expect(WorkListing(nothing, of: .with(.none, orgId: nil), query: "") == .noOrganization)
    }

    /// Atrapa: una recarga que vacía lo que ya se estaba leyendo.
    @Test
    func rowsStayWhileTheListReloads() {
        let groups = [WorkGroup(spaceId: "s1", name: "Product", rows: [])]
        let content = WorkContent(groups: groups, emptyReason: "why")
        #expect(WorkListing(content, of: .with(.none.with(loading: true)), query: "") == .groups(groups))
    }
}

extension Stage.Ready {
    fileprivate static func with(_ work: MyWorkState, orgId: String? = "o1") -> Stage.Ready {
        Stage.Ready(orgs: OrgsState(orgs: [], currentOrgId: orgId, loading: false, error: nil), tree: .none, myWork: work)
    }
}

extension MyWorkState {
    fileprivate func with(tasks: [OpenTask] = [], loading: Bool = false, error: String? = nil, loadedKey: String? = nil) -> MyWorkState {
        var state = self
        state.tasks = tasks
        state.loading = loading
        state.error = error
        state.loadedKey = loadedKey
        return state
    }
}
