@testable import Cac

extension Session {
    static let ana = Session(
        id: "u1", username: "ana", name: nil, email: nil, superadmin: false, mustChangePassword: false, scopes: [], locale: nil)
    static let bob = Session(
        id: "u2", username: "bob", name: nil, email: nil, superadmin: false, mustChangePassword: false, scopes: [], locale: nil)
}

extension OrgsState {
    static let none = OrgsState(orgs: [], currentOrgId: nil, loading: false, error: nil)
}

extension TreeState {
    static let none = TreeState(spaces: [], orgId: nil, loading: false, error: nil, docMarks: [:], decided: [:], general: nil, failure: nil)
}

extension MyWorkState {
    static let none = MyWorkState(
        lens: .assigned, scope: nil, orgId: nil, includeClosed: false, tasks: [], loading: false, error: nil, loadedKey: nil,
        brief: nil)
}

extension OpenTask {
    static let any = OpenTask(
        id: "t1", seq: 1, title: "task", priority: "none", dueAt: nil, dueDay: nil, status: "todo", flow: nil, statusName: "",
        statusKind: "", listId: "l1", listName: "", spaceId: "s1", spaceName: "", updatedAt: "", autonomy: "", subtasksDone: 0,
        subtasksTotal: 0, parentSeq: nil, parentTitle: nil, assignee: nil, folio: nil, tags: [], category: "", area: "")
}

extension ConnectionState {
    static let fine = ConnectionState(status: .open, detail: nil, lasting: false, failures: 0, lastError: nil)
    static let lost = ConnectionState(status: .down, detail: nil, lasting: true, failures: 0, lastError: nil)
}

extension Workspace {
    static func of(
        _ orgs: OrgsState, visit: UInt64 = 2, session: Session? = .bob, gate: Gate = .open, connection: ConnectionState = .fine
    ) -> Workspace {
        Workspace(
            visit: visit, gate: gate, session: session, orgs: orgs, tree: .none, myWork: .none,
            connection: connection)
    }
}
