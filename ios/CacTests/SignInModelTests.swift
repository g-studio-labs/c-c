import Testing

@testable import Cac

@MainActor
struct SignInModelTests {
    private let texts = Texts(locale: .en)

    /// Atrapa: la contraseña de quien entró esperando en el formulario a quien venga después.
    @Test
    func signingInEmptiesTheForm() async {
        let model = filled()
        let door = FakeDoor { $0.session = .ana }
        await model.submit(to: door, texts: texts)
        #expect(door.attempts == ["ana"])
        #expect(isEmpty(model))
    }

    /// Atrapa: lo mismo cuando `login` lanza y la persona sí está dentro (no se pudo guardar la sesión).
    @Test
    func aSessionThatCouldNotBeStoredEmptiesTheFormToo() async {
        let model = filled()
        let door = FakeDoor {
            $0.session = .ana
            throw CacError.Storage(reason: "OSStatus -34018")
        }
        await model.submit(to: door, texts: texts)
        #expect(isEmpty(model))
    }

    /// Atrapa: un «no» que no se dice, que borra lo escrito o que deja el botón apagado.
    @Test
    func aRefusalSaysSoAndKeepsWhatWasTyped() async {
        let model = filled()
        let door = FakeDoor { _ in throw CacError.Server(status: 401, code: "invalid-credentials", phrase: "") }
        await model.submit(to: door, texts: texts)
        #expect(model.problem != nil)
        #expect(model.username == "ana")
        #expect(model.password == "password-1")
        await model.submit(to: door, texts: texts)
        #expect(door.attempts.count == 2)
    }

    /// Atrapa: una contraseña corta que ni entra ni dice por qué.
    @Test
    func aPasswordThatCannotBeRightSaysSoWithoutAsking() async {
        let model = filled(password: "short")
        let door = FakeDoor { $0.session = .ana }
        await model.submit(to: door, texts: texts)
        #expect(model.problem != nil)
        #expect(door.attempts.isEmpty)
    }

    /// Atrapa: el «no» de antes a la vista mientras se vuelve a intentar.
    @Test
    func tryingAgainTakesTheLastProblemAway() async {
        let model = filled()
        var shown: [String?] = []
        let door = FakeDoor { _ in
            shown.append(model.problem)
            throw CacError.Network(reason: "")
        }
        await model.submit(to: door, texts: texts)
        await model.submit(to: door, texts: texts)
        #expect(shown == [nil, nil])
    }

    /// Atrapa: que el espacio que añade el teclado al autocompletar haga fallar un usuario correcto.
    @Test
    func aSpaceAroundTheUsernameIsNotSent() async {
        let model = filled(username: " ana ")
        let door = FakeDoor { $0.session = .ana }
        await model.submit(to: door, texts: texts)
        #expect(door.attempts == ["ana"])
    }

    /// Atrapa: dos toques seguidos que abren dos sesiones.
    @Test
    func aSecondTapWhileSigningInDoesNothing() async {
        let model = filled()
        let door = FakeDoor { door in
            await model.submit(to: door, texts: texts)
            door.session = .ana
        }
        await model.submit(to: door, texts: texts)
        #expect(door.attempts.count == 1)
    }

    private func filled(username: String = "ana", password: String = "password-1") -> SignInModel {
        let model = SignInModel()
        model.username = username
        model.password = password
        return model
    }

    private func isEmpty(_ model: SignInModel) -> Bool {
        model.username.isEmpty && model.password.isEmpty && model.problem == nil
    }
}

private final class FakeDoor: SignInDoor {
    var session: Session?
    private(set) var attempts: [String] = []
    private var answering = false
    private let answer: @MainActor (FakeDoor) async throws -> Void

    init(answer: @escaping @MainActor (FakeDoor) async throws -> Void) {
        self.answer = answer
    }

    func login(username: String, password: String) async throws {
        attempts.append(username)
        // Una segunda llamada a medias sólo se cuenta: contestarla sería no acabar nunca.
        guard !answering else { return }
        answering = true
        defer { answering = false }
        try await answer(self)
    }
}
