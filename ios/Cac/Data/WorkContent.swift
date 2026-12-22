/// Lo que dice la lista de «Mi trabajo», todo del core. Las filas se leen un
/// momento después que `ready`; si en medio cambió algo, el core avisa y se lee otra vez.
struct WorkContent: Equatable {
    /// De qué estado se leyó: el de ahora puede ir ya por delante, y juntarlos
    /// diría de una lista recién llegada lo que se decía mientras cargaba.
    let ready: Stage.Ready
    /// Con qué búsqueda se leyó: la escrita puede ir ya por delante.
    let query: String
    let groups: [WorkGroup]
    /// Clave del catálogo que explica una lista sin filas.
    let emptyReason: String
}

extension CacCore {
    /// Fuera del hilo principal: agrupa y pone nombre al día de cada tarea.
    @concurrent
    nonisolated func workContent(of ready: Stage.Ready, query: String, locale: Locale) async -> WorkContent {
        let filter = TaskFilter(query: query, assignee: "", priority: "", tag: "", category: "", area: "")
        return WorkContent(
            ready: ready, query: query, groups: myWorkGroups(filter: filter, locale: locale), emptyReason: myWorkEmptyReason())
    }
}
