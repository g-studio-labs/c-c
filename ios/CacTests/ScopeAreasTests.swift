import Testing

@testable import Cac

struct ScopeAreasTests {
    private let areas = ScopeArea.all(
        in: TreeState(
            spaces: [
                .named(
                    "s1", "Diseño",
                    folders: [.named("f1", "Clientes", folders: [.named("f2", "México", lists: ["l2"])], lists: ["l1"])]),
                .named("s2", "Operations", lists: ["l3"]),
                .named("s0", "General", kind: "general"),
            ], orgId: "o1", loading: false, error: nil, docMarks: [:], decided: [:]),
        wholeSpace: "Whole")

    /// Atrapa: una lista dentro de una carpeta que no se puede elegir, y la sala general, que no tiene tareas.
    @Test
    func everySpaceAndEveryListIsThere() {
        #expect(areas.map(\.name) == ["Diseño", "Operations"])
        #expect(areas.first?.places.map(\.label) == ["Whole", "Clientes / list l1", "Clientes / México / list l2"])
    }

    /// Atrapa: acotar a un sitio y ver otro; la organización es la que hace que un ámbito viejo se tire.
    @Test
    func whatIsChosenIsWhatTheCoreNeeds() {
        #expect(areas.first?.places.first?.scope == WorkScope(kind: .space, id: "s1", name: "Diseño", orgId: "o1"))
        #expect(areas.last?.places.last?.scope == WorkScope(kind: .list, id: "l3", name: "list l3", orgId: "o1"))
    }

    /// Atrapa: no encontrar «Diseño» escribiendo «diseno», ni lo que está dentro de «México».
    @Test
    func aSearchIgnoresAccentsAndCase() {
        #expect(areas.matching(" DISENO ").map(\.places.count) == [3])
        #expect(areas.matching("mexico").map { $0.places.map(\.scope.id) } == [["l2"]])
    }

    /// Atrapa: espacios sin ningún sitio dentro entre los resultados, y una búsqueda vacía que no enseña nada.
    @Test
    func onlyWhatMatchesStays() {
        #expect(areas.matching("nowhere").isEmpty)
        #expect(areas.matching("  ") == areas)
    }
}

extension SpaceTree {
    fileprivate static func named(_ id: String, _ name: String, kind: String? = nil, folders: [FolderTree] = [], lists: [String] = [])
        -> SpaceTree
    {
        SpaceTree(
            id: id, key: nil, orgId: "o1", name: name, color: "", projectId: nil, kind: kind, folders: folders,
            lists: lists.map(ListSummary.named), people: [])
    }
}

extension FolderTree {
    fileprivate static func named(_ id: String, _ name: String, folders: [FolderTree] = [], lists: [String] = []) -> FolderTree {
        FolderTree(id: id, name: name, folders: folders, lists: lists.map(ListSummary.named))
    }
}

extension ListSummary {
    fileprivate static func named(_ id: String) -> ListSummary {
        ListSummary(id: id, name: "list \(id)", openCount: 0, projectId: nil, taskCount: 0)
    }
}
