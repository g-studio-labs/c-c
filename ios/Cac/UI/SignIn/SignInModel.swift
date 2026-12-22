import Observation

/// Lo que el formulario necesita de quien guarda la sesión.
@MainActor
protocol SignInDoor: AnyObject {
    var session: Session? { get }
    func login(username: String, password: String) async throws
}

@MainActor
@Observable
final class SignInModel {
    var username = ""
    var password = ""
    private(set) var working = false
    private(set) var problem: String?

    func submit(to door: some SignInDoor, texts: Texts) async {}
}
