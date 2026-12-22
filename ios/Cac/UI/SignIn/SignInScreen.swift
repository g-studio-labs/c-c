import SwiftUI

struct SignInScreen: View {
    let store: CoreStore

    private enum Field { case username, password, shownPassword }

    @State private var model = SignInModel()
    @State private var showsPassword = false
    @FocusState private var focus: Field?
    @Environment(\.texts) private var texts

    var body: some View {
        FormCard {
            Brand()
            Text("signIn.lead").font(.subheadline).foregroundStyle(Palette.mutedForeground)
            Group {
                username
                password
            }
            .disabled(model.working)
            forgot
            if let problem = model.problem { ProblemBox(phrase: problem) }
            ProminentButton(Text(texts[model.working ? "common:misc.signingIn" : "common:misc.signIn"]), wide: true, action: submit)
                .disabled(model.working)
                .accessibilityIdentifier("sign-in")
        }
        .onChange(of: model.problem) { _, problem in
            if let problem { AccessibilityNotification.Announcement(problem).post() }
        }
    }

    private var username: some View {
        FormField(name: texts["common:misc.username"]) {
            TextField(texts["common:misc.username"], text: $model.username, prompt: Text(verbatim: ""))
                .textContentType(.username)
                .keyboardType(.emailAddress)
                .plainTyping()
                .submitLabel(.next)
                .focused($focus, equals: .username)
                .onSubmit { focus = passwordField }
                .accessibilityIdentifier("username")
        }
    }

    private var password: some View {
        FormField(name: texts["common:misc.password"]) {
            // Los dos a la vez y uno a la vista: quitar el seguro, que es lo
            // sencillo, hace que iOS ofrezca guardar la contraseña a medio escribir.
            ZStack {
                passwordInput(.shownPassword) {
                    TextField(texts["common:misc.password"], text: $model.password, prompt: Text(verbatim: "")).plainTyping()
                }
                passwordInput(.password) {
                    SecureField(texts["common:misc.password"], text: $model.password, prompt: Text(verbatim: "")).textContentType(.password)
                }
            }
            Button(action: togglePassword) {
                Image(systemName: showsPassword ? "eye.slash" : "eye")
                    .foregroundStyle(Palette.mutedForeground)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(.rect)
            }
            .accessibilityLabel(texts[showsPassword ? "common:misc.hidePassword" : "common:misc.showPassword"])
            .accessibilityIdentifier("show-password")
        }
    }

    private var passwordField: Field { showsPassword ? .shownPassword : .password }

    private func passwordInput(_ field: Field, @ViewBuilder _ input: () -> some View) -> some View {
        input()
            .submitLabel(.go)
            .focused($focus, equals: field)
            .onSubmit(submit)
            .opacity(field == passwordField ? 1 : 0)
            // Oculto no basta: el tabulador se pararía en él.
            .disabled(field != passwordField)
            .accessibilityHidden(field != passwordField)
            .accessibilityIdentifier("password")
    }

    private func togglePassword() {
        let wasTyping = focus == passwordField
        showsPassword.toggle()
        // En la vuelta siguiente: el que aparece sigue apagado hasta que se repinte.
        if wasTyping { _Concurrency.Task { focus = passwordField } }
    }

    /// El enlace por correo se pide en la web.
    @ViewBuilder private var forgot: some View {
        if let page = MobileConfig.ofThisBuild.webSignIn {
            Link(destination: page) {
                Text(texts["common:account.forgot"])
                    .font(.subheadline)
                    .foregroundStyle(Palette.mutedForeground)
                    .multilineTextAlignment(.leading)
                    .frame(minHeight: 44)
                    .contentShape(.rect)
            }
            .padding(.vertical, -10)
            .accessibilityIdentifier("forgot")
        }
    }

    private func submit() {
        _Concurrency.Task { await model.submit(to: store, texts: texts) }
    }
}

private struct ProblemBox: View {
    let phrase: String

    var body: some View {
        Text(phrase)
            .font(.subheadline)
            .foregroundStyle(Palette.destructive)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.destructive.opacity(0.12), in: .rect(cornerRadius: 10))
            .accessibilityIdentifier("problem")
    }
}

extension View {
    /// Lo que se escribe no son palabras.
    fileprivate func plainTyping() -> some View {
        textInputAutocapitalization(.never).autocorrectionDisabled()
    }
}
