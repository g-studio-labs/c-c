import Testing

@testable import Cac

struct WorkListingTests {

    /// Atrapa: una búsqueda sin resultados contada como «no tienes trabajo».
    @Test
    func aSearchWithoutResultsIsNotAnEmptyList() {
        let work = MyWorkState.none.with(tasks: [.any], loadedKey: "k")
        #expect(WorkListing(.nothing("zzz"), of: .with(work)) == .noMatch)
        #expect(WorkListing(.nothing("  "), of: .with(work)) == .empty(reason: "why"))
    }

    /// Atrapa: buscar en una lista vacía o que falló, y que eche la culpa a la búsqueda.
    @Test
    func aSearchDoesNotHideWhyThereIsNothing() {
        #expect(WorkListing(.nothing("zzz"), of: .with(.none.with(loadedKey: "k"))) == .empty(reason: "why"))
        #expect(WorkListing(.nothing("zzz"), of: .with(.none.with(error: "500", loadedKey: "k"))) == .failed(reason: "why"))
    }

    /// Atrapa: «no hay nada» un momento antes de que llegue la lista.
    @Test
    func nothingIsSaidOfAListThatIsStillLoading() {
        #expect(WorkListing(nil, of: .with(.none.with(loadedKey: "k"))) == .loading)
        #expect(WorkListing(.nothing(), of: .with(.none)) == .loading)
        #expect(WorkListing(.nothing(), of: .with(.none.with(loading: true, loadedKey: "k"))) == .loading)
    }

    /// Atrapa: llegar la lista y, mientras se agrupa, decir «0 visibles» y la frase de cargar en vez del esqueleto.
    @Test
    func aListThatHasJustArrivedStillLoadsUntilItIsRead() {
        let readBefore = WorkContent.nothing(from: .with(.none.with(loading: true)))
        #expect(WorkListing(readBefore, of: .with(.none.with(tasks: [.any], loadedKey: "k"))) == .loading)
        let searched = WorkContent.nothing("cert", from: .with(.none.with(loading: true)))
        #expect(WorkListing(searched, of: .with(.none.with(tasks: [.any], loadedKey: "k"))) == .loading)
    }

    /// Atrapa: a quien no es de ninguna organización, una carga que no acaba nunca.
    @Test
    func whoHasNoOrganizationIsToldSo() {
        #expect(WorkListing(.nothing(), of: .with(.none, orgId: nil)) == .noOrganization)
    }

    /// Atrapa: una recarga que vacía lo que ya se estaba leyendo.
    @Test
    func rowsStayWhileTheListReloads() {
        let groups = [WorkGroup(spaceId: "s1", name: "Product", rows: [])]
        let content = WorkContent(ready: .with(.none), query: "", groups: groups, emptyReason: "why")
        #expect(WorkListing(content, of: .with(.none.with(loading: true))) == .groups(groups))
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
    fileprivate static func nothing(_ query: String = "", from ready: Stage.Ready = .with(.none)) -> WorkContent {
        WorkContent(ready: ready, query: query, groups: [], emptyReason: "why")
    }
}
