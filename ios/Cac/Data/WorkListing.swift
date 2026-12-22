/// Qué enseña la lista de «Mi trabajo»: las tareas, o por qué no hay ninguna.
enum WorkListing: Equatable {
    case loading
    case groups([WorkGroup])
    /// Hay tareas, pero ninguna es la que se busca.
    case noMatch
    case failed(reason: String)
    case noOrganization
    case empty(reason: String)

    init(_ content: WorkContent?, of ready: Stage.Ready, query: String) {
        let work = ready.myWork
        guard let content else {
            self = .loading
            return
        }
        if !content.groups.isEmpty {
            self = .groups(content.groups)
        } else if !query.allSatisfy(\.isWhitespace), !work.tasks.isEmpty {
            self = .noMatch
        } else if work.error != nil {
            self = .failed(reason: content.emptyReason)
        } else if ready.orgs.currentOrgId == nil {
            self = .noOrganization
        } else if work.loading || work.loadedKey == nil {
            self = .loading
        } else {
            self = .empty(reason: content.emptyReason)
        }
    }
}
