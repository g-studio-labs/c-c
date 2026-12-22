/// Lo que dice la lista de «Mi trabajo», todo del core y del mismo momento.
struct WorkContent: Equatable {
    /// Con qué búsqueda se leyó: la escrita puede ir ya por delante.
    let query: String
    let groups: [WorkGroup]
    /// Clave del catálogo que explica una lista sin filas.
    let emptyReason: String
}

extension CacCore {
    /// Fuera del hilo principal: agrupa y pone nombre al día de cada tarea.
    @concurrent
    nonisolated func workContent(query: String, locale: Locale) async -> WorkContent {
        let filter = TaskFilter(query: query, assignee: "", priority: "", tag: "", category: "", area: "")
        return WorkContent(query: query, groups: myWorkGroups(filter: filter, locale: locale), emptyReason: myWorkEmptyReason())
    }
}
