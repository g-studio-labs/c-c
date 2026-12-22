import SwiftUI

/// Las organizaciones y la cuenta. Lo demás de la hoja de la web llega con cada pantalla.
struct MoreScreen: View {
    let inside: Stage.Inside
    let switchOrg: (String) -> Void
    let logOut: () async -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        List {
            if case .ready(let ready) = inside.content, !ready.orgs.orgs.isEmpty { organizations(ready) }
            Section {
                PersonRow(session: inside.session)
                LogOutButton(logOut: logOut) { leaving in
                    Label {
                        Text(texts["nav:account.logOut"]).foregroundStyle(leaving ? Palette.mutedForeground : Palette.foreground)
                    } icon: {
                        if leaving {
                            ProgressView()
                        } else {
                            Image(systemName: "rectangle.portrait.and.arrow.right").foregroundStyle(Palette.mutedForeground)
                        }
                    }
                }
            } footer: {
                Text(version).foregroundStyle(Palette.mutedForeground)
            }
            .listRowBackground(Palette.card)
        }
        .cacList()
    }

    private func organizations(_ ready: Stage.Ready) -> some View {
        Section {
            ForEach(ready.orgs.orgs, id: \.id) { org in
                // El árbol sólo conoce los espacios de la organización que se mira.
                let spaces = ready.tree.orgId == org.id ? UInt32(ready.tree.spaces.count) : 0
                let isCurrent = org.id == ready.orgs.currentOrgId
                OptionRow(name: org.name, hint: orgHint(org: org, spaces: spaces, locale: texts.locale), isChosen: isCurrent) {
                    if !isCurrent { switchOrg(org.id) }
                }
            }
        } header: {
            Text(texts["common:misc.organizations"]).foregroundStyle(Palette.mutedForeground).textCase(nil)
        }
    }

    private var version: String {
        let number = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        return texts["common:appMenu.version"].replacing("{{version}}", with: number ?? "")
    }
}

private struct PersonRow: View {
    let session: Session

    @ScaledMetric(relativeTo: .headline) private var faceSize = 40

    var body: some View {
        HStack(spacing: 12) {
            Text(initials(name: session.name, username: session.username))
                .font(.subheadline.weight(.medium))
                .foregroundStyle(Palette.sidebarAccentForeground)
                .frame(width: faceSize, height: faceSize)
                .background(Palette.sidebarAccent, in: .circle)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.headline).foregroundStyle(Palette.foreground)
                if let email = session.email { Text(email).font(.footnote).foregroundStyle(Palette.mutedForeground) }
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var name: String {
        guard let name = session.name, !name.allSatisfy(\.isWhitespace) else { return session.username }
        return name
    }
}
