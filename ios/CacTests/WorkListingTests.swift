import Testing

@testable import Cac

struct WorkListingTests {

    /// Atrapa: una búsqueda sin resultados contada como «no tienes trabajo».
    @Test
    func aSearchWithoutResultsIsNotAnEmptyList() {
        let work = MyWorkState.none.with(tasks: [.any], loadedKey: "k")
        #expect(WorkListing(.nothing("zzz", from: .with(work))) == .noMatch)
        #expect(WorkListing(.nothing("  ", from: .with(work))) == .empty(reason: "why"))
    }

    /// Atrapa: buscar en una lista vacía o que falló, y que eche la culpa a la búsqueda.
    @Test
    func aSearchDoesNotHideWhyThereIsNothing() {
        #expect(WorkListing(.nothing("zzz", from: .with(.none.with(loadedKey: "k")))) == .empty(reason: "why"))
        #expect(WorkListing(.nothing("zzz", from: .with(.none.with(error: "500", loadedKey: "k")))) == .failed(reason: "why"))
    }

    /// Atrapa: «no hay nada» un momento antes de que llegue la lista.
    @Test
    func nothingIsSaidOfAListThatIsStillLoading() {
        #expect(WorkListing(nil) == .loading)
        #expect(WorkListing(.nothing(from: .with(.none))) == .loading)
        #expect(WorkListing(.nothing(from: .with(.none.with(loading: true, loadedKey: "k")))) == .loading)
    }

    /// Atrapa: a quien no es de ninguna organización, una carga que no acaba nunca.
    @Test
    func whoHasNoOrganizationIsToldSo() {
        #expect(WorkListing(.nothing(from: .with(.none, orgId: nil))) == .noOrganization)
    }

    /// Atrapa: una recarga que vacía lo que ya se estaba leyendo.
    @Test
    func rowsStayWhileTheListReloads() {
        let groups = [WorkGroup(spaceId: "s1", name: "Product", rows: [])]
        let content = WorkContent(ready: .with(.none.with(loading: true)), query: "", groups: groups, emptyReason: "why")
        #expect(WorkListing(content) == .groups(groups))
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

extension WorkContent {
    fileprivate static func nothing(_ query: String = "", from ready: Stage.Ready) -> WorkContent {
        WorkContent(ready: ready, query: query, groups: [], emptyReason: "why")
    }
}
