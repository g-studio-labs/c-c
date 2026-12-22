import Foundation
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

    func submit(to door: some SignInDoor, texts: Texts) async {
        guard !working else { return }
        switch checkSignIn(username: username, password: password) {
        case .incomplete: return
        case .problem(let key): problem = texts[key]
        case .ready: await signIn(to: door, texts: texts)
        }
    }

    private func signIn(to door: some SignInDoor, texts: Texts) async {
        working = true
        problem = nil
        do {
            try await door.login(username: username.trimmingCharacters(in: .whitespacesAndNewlines), password: password)
        } catch {
            problem = texts.phrase(for: error, attempting: "common:misc.authFailed")
        }
        // No sólo si fue bien: con una sesión que no se pudo guardar la persona
        // también está dentro, y la contraseña seguiría aquí cuando salga.
        if door.session != nil { empty() }
        working = false
    }

    private func empty() {
        username = ""
        password = ""
        problem = nil
    }
}
