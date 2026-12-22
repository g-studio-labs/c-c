import SwiftUI

struct AccountScreen: View {
    let session: Session
    let logOut: () -> Void

    @ScaledMetric(relativeTo: .title) private var faceSize = 72
    @Environment(\.texts) private var texts

    var body: some View {
        List {
            Section { person }
            Section {
                Button(texts["nav:account.logOut"], role: .destructive, action: logOut)
                    .foregroundStyle(Palette.destructive)
                    .accessibilityIdentifier("log-out")
            } footer: {
                Text(version).foregroundStyle(Palette.mutedForeground)
            }
            .listRowBackground(Palette.card)
        }
        .cacList()
    }

    private var person: some View {
        VStack(spacing: 8) {
            Text(initials(name: session.name, username: session.username))
                .font(.title)
                .foregroundStyle(Palette.sidebarAccentForeground)
                .frame(width: faceSize, height: faceSize)
                .background(Palette.sidebarAccent, in: .circle)
                .accessibilityHidden(true)
            Text(name).font(.title2.weight(.semibold)).foregroundStyle(Palette.foreground)
            if let email = session.email {
                Text(email).font(.subheadline).foregroundStyle(Palette.mutedForeground)
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .bareRow()
    }

    private var name: String {
        guard let name = session.name, !name.allSatisfy(\.isWhitespace) else { return session.username }
        return name
    }

    private var version: String {
        let number = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        return texts["common:appMenu.version"].replacing("{{version}}", with: number ?? "")
    }
}
