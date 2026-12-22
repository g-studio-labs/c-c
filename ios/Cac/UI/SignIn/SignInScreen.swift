import SwiftUI

struct SignInScreen: View {
    let store: CoreStore

    private enum Field { case username, password }

    @State private var model = SignInModel()
    @FocusState private var focus: Field?
    @Environment(\.texts) private var texts

    var body: some View {
        FormColumn {
            Text(verbatim: "cac")
                .font(.largeTitle.bold())
                .foregroundStyle(Palette.primary)
                .accessibilityAddTraits(.isHeader)
            Text("signIn.lead")
                .foregroundStyle(Palette.mutedForeground)
                .multilineTextAlignment(.center)
            fields.disabled(model.working)
            if let problem = model.problem {
                Text(problem)
                    .font(.callout)
                    .foregroundStyle(Palette.destructive)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("problem")
            }
            ProminentButton(Text(texts[model.working ? "common:misc.signingIn" : "common:misc.signIn"]), wide: true, action: submit)
                .disabled(model.working)
                .accessibilityIdentifier("sign-in")
        }
        .onChange(of: model.problem) { _, problem in
            if let problem { AccessibilityNotification.Announcement(problem).post() }
        }
    }

    @ViewBuilder private var fields: some View {
        TextField(texts["common:misc.username"], text: $model.username, prompt: prompt("common:misc.username"))
            .textContentType(.username)
            .keyboardType(.emailAddress)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.next)
            .focused($focus, equals: .username)
            .onSubmit { focus = .password }
            .formField()
            .accessibilityIdentifier("username")
        SecureField(texts["common:misc.password"], text: $model.password, prompt: prompt("common:misc.password"))
            .textContentType(.password)
            .submitLabel(.go)
            .focused($focus, equals: .password)
            .onSubmit(submit)
            .formField()
            .accessibilityIdentifier("password")
    }

    /// El gris del sistema no llega al contraste mínimo, y aquí es lo único que dice qué va en cada campo.
    private func prompt(_ key: String) -> Text {
        Text(texts[key]).foregroundStyle(Palette.mutedForeground)
    }

    private func submit() {
        _Concurrency.Task { await model.submit(to: store, texts: texts) }
    }
}

extension View {
    fileprivate func formField() -> some View {
        padding(.horizontal, 14)
            .frame(minHeight: 50)
            .background(Palette.card, in: .rect(cornerRadius: 12))
            .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Palette.borderStrong) }
    }
}
