//! La organización que se mira y las invitaciones que le llegan a quien mira.
//! Quién administra, qué se lista y qué se dice de cada cosa es del core
//! (`org_admin`). No se guarda nada: cada lectura va al servidor.

use cac_core::{
    account_notice, can_manage_org, error_phrase, invitation_deadline, member_face, members_matching, org_summary, text, text_with, valid_email, AccountNotice, AddOutcome, ApiError, Core, Invitation, Locale, OrgMember, Organization, PersonHit, ReportProject,
    ORG_ROLES,
};

use crate::{CacCore, CacError};

#[derive(Debug, Clone, uniffi::Record)]
pub struct OrgRole {
    pub role: String,
    pub label: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct OrgMemberRow {
    pub user_id: String,
    pub name: String,
    /// `@usuario` y el correo; el provisional de quien no terminó no se enseña.
    pub detail: String,
    pub role: String,
    pub role_label: String,
    pub email: String,
    /// Quien mira: no se quita ni se cambia el papel desde aquí.
    pub me: bool,
    pub setup_pending: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct OrgInviteRow {
    pub id: String,
    /// A quién se invitó, o a qué organización invitan.
    pub who: String,
    pub invited_by: String,
    pub role_label: String,
    pub deadline: String,
    pub expired: bool,
}

/// Un proyecto de reportes, sin su llave ni nada que la dé.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OrgIntegrationRow {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub status: String,
    pub limits: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct OrgView {
    pub name: String,
    pub summary: String,
    pub can_manage: bool,
    /// Se leyó la organización: sin ella no hay nada que ofrecer.
    pub loaded: bool,
    pub roles: Vec<OrgRole>,
    pub members: Vec<OrgMemberRow>,
    pub sent: Vec<OrgInviteRow>,
    pub received: Vec<OrgInviteRow>,
    pub integrations: Vec<OrgIntegrationRow>,
    /// No se pudo leer: una lista vacía no quiere decir que no haya nadie.
    pub problem: Option<String>,
}

fn role_label(role: &str, locale: Locale) -> String {
    text(locale, &format!("common:roles.{role}"))
}

fn member_row(member: &OrgMember, me: &str, locale: Locale) -> OrgMemberRow {
    let (name, handle) = member_face(member);
    let detail = [handle, member.email.clone().filter(|email| *email != name)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    OrgMemberRow {
        user_id: member.user_id.clone(),
        name,
        detail,
        role: member.role.clone(),
        role_label: role_label(&member.role, locale),
        email: member.email.clone().unwrap_or_default(),
        me: member.user_id == me,
        setup_pending: member.setup_pending,
    }
}

fn invite_row(invitation: &Invitation, who: String, locale: Locale) -> OrgInviteRow {
    let (expired, deadline) = invitation_deadline(invitation.expires_at.as_deref(), &chrono::Local::now(), locale);
    OrgInviteRow { id: invitation.id.clone(), who, invited_by: invitation.invited_by.clone(), role_label: role_label(&invitation.role, locale), deadline, expired }
}

fn integration_row(project: &ReportProject, locale: Locale) -> OrgIntegrationRow {
    let per_hour = project.rate_limit_per_hour.to_string();
    let per_reporter = project.rate_limit_per_reporter_per_hour.to_string();
    OrgIntegrationRow {
        id: project.id.clone(),
        name: project.name.clone(),
        active: project.is_active,
        status: text(locale, if project.is_active { "org:active" } else { "org:paused" }),
        limits: text_with(locale, "org:limitsLine", &[("perHour", &per_hour), ("perReporter", &per_reporter)]),
    }
}

fn current(core: &Core) -> Option<Organization> {
    core.orgs().state().current().cloned()
}

/// Sobre la organización que se mira; sin ninguna no hay nada que hacer.
async fn on_current<T, F, Fut>(core: Core, work: F) -> Result<T, CacError>
where
    F: FnOnce(Core, String) -> Fut,
    Fut: std::future::Future<Output = Result<T, ApiError>>,
{
    let Some(org) = current(&core) else { return Err(CacError::SessionExpired) };
    Ok(work(core, org.id).await?)
}

#[uniffi::export]
pub fn is_valid_email(email: String) -> bool {
    valid_email(&email)
}

/// Lo que dice el botón que confirma un cambio de papel.
#[uniffi::export]
pub fn role_change_label(who: String, role: String, locale: Locale) -> String {
    let key = match role.as_str() {
        "admin" => "org:makeAdmin",
        "viewer" => "org:makeViewer",
        _ => "org:makeMember",
    };
    text_with(locale, key, &[("who", &who)])
}

/// Por qué no se pudo cambiar o quitar a alguien. Un 409 es una regla del
/// servidor (no dejar la organización sin quien la administre): se dice la suya.
#[uniffi::export]
pub fn member_change_phrase(locale: Locale, error: CacError, fallback_key: String) -> String {
    let error = error.into_core();
    let fallback = (!matches!(error, ApiError::Server { status: 409, .. })).then_some(fallback_key.as_str());
    error_phrase(locale, &error, fallback)
}

/// La vista sin lo que se acaba de aceptar, rechazar, revocar o quitar: releer
/// tarda, y mientras la fila no puede seguir ofreciendo lo que ya se hizo.
#[uniffi::export]
pub fn org_view_without(mut view: OrgView, id: String) -> OrgView {
    view.received.retain(|one| one.id != id);
    view.sent.retain(|one| one.id != id);
    view.members.retain(|one| one.user_id != id);
    view
}

#[uniffi::export]
impl CacCore {
    /// `query` filtra los miembros por usuario o correo.
    pub async fn org_view(&self, query: String, locale: Locale) -> OrgView {
        self.run(move |core| async move {
            let org = current(&core);
            let session = core.session();
            let superadmin = session.as_ref().is_some_and(|session| session.superadmin);
            let me = session.map(|session| session.id).unwrap_or_default();
            let can_manage = org.as_ref().is_some_and(|org| can_manage_org(org, superadmin));
            let mut view = OrgView {
                name: org.as_ref().map(|org| org.name.clone()).unwrap_or_default(),
                summary: org.as_ref().map(|org| org_summary(org, superadmin, 0, locale)).unwrap_or_default(),
                can_manage,
                loaded: false,
                roles: ORG_ROLES.iter().map(|role| OrgRole { role: role.to_string(), label: role_label(role, locale) }).collect(),
                members: Vec::new(),
                sent: Vec::new(),
                received: Vec::new(),
                integrations: Vec::new(),
                problem: None,
            };
            let failed = |error: ApiError| Some(error_phrase(locale, &error, Some("org:errLoad")));
            match core.orgs().my_invitations().await {
                Ok(received) => view.received = received.iter().map(|one| invite_row(one, one.org_name.clone(), locale)).collect(),
                Err(error) => view.problem = failed(error),
            }
            let Some(org) = org else { return view };
            match core.orgs().members(&org.id).await {
                Ok(members) => {
                    view.loaded = true;
                    view.members = members_matching(&members, &query, "").iter().map(|member| member_row(member, &me, locale)).collect();
                }
                Err(error) => view.problem = failed(error),
            }
            // Las que mandó la organización sólo las ve quien administra.
            if can_manage {
                match core.orgs().sent_invitations(&org.id).await {
                    Ok(sent) => view.sent = sent.iter().map(|one| invite_row(one, one.invited_user.clone().unwrap_or_default(), locale)).collect(),
                    Err(error) => view.problem = failed(error),
                }
                match core.orgs().integrations(&org.id).await {
                    Ok(projects) => view.integrations = projects.iter().map(|project| integration_row(project, locale)).collect(),
                    Err(error) => view.problem = failed(error),
                }
            }
            view
        })
        .await
    }

    /// Gente de la plataforma, para invitarla.
    pub async fn search_people(&self, query: String) -> Result<Vec<PersonHit>, CacError> {
        self.run(move |core| async move { Ok(core.orgs().search_people(&query).await?) }).await
    }

    /// Añade directamente, o invita si no es de tu gente.
    pub async fn add_org_member(&self, user_id: String, role: String) -> Result<AddOutcome, CacError> {
        self.run(move |core| on_current(core, move |core, org| async move { core.orgs().add_or_invite(&org, &user_id, &role).await })).await
    }

    pub async fn invite_org_member(&self, user_id: String, role: String) -> Result<(), CacError> {
        self.run(move |core| on_current(core, move |core, org| async move { core.orgs().invite(&org, &user_id, &role).await })).await
    }

    /// Alta por correo. Si el correo no salió, trae el enlace para pasarlo.
    pub async fn create_org_account(&self, name: String, email: String, role: String, locale: Locale) -> Result<AccountNotice, CacError> {
        self.run(move |core| {
            on_current(core, move |core, org| async move {
                let org_name = current(&core).map(|org| org.name).unwrap_or_default();
                let out = core.orgs().create_account(&org, &name, &email, &role).await?;
                Ok(account_notice(&out, &name, &email, &org_name, locale))
            })
        })
        .await
    }

    /// Otro enlace para quien no terminó el registro; el anterior deja de valer.
    pub async fn resend_org_account_link(&self, user_id: String, name: String, email: String, locale: Locale) -> Result<AccountNotice, CacError> {
        self.run(move |core| {
            on_current(core, move |core, org| async move {
                let org_name = current(&core).map(|org| org.name).unwrap_or_default();
                let out = core.orgs().resend_account_link(&org, &user_id).await?;
                Ok(account_notice(&out, &name, &email, &org_name, locale))
            })
        })
        .await
    }

    pub async fn set_org_role(&self, user_id: String, role: String) -> Result<(), CacError> {
        self.run(move |core| on_current(core, move |core, org| async move { core.orgs().set_member_role(&org, &user_id, &role).await })).await
    }

    pub async fn remove_org_member(&self, user_id: String) -> Result<(), CacError> {
        self.run(move |core| on_current(core, move |core, org| async move { core.orgs().remove_member(&org, &user_id).await })).await
    }

    pub async fn resend_org_invitation(&self, invitation_id: String) -> Result<(), CacError> {
        self.run(move |core| on_current(core, move |core, org| async move { core.orgs().resend_invitation(&org, &invitation_id).await })).await
    }

    pub async fn revoke_org_invitation(&self, invitation_id: String) -> Result<(), CacError> {
        self.run(move |core| on_current(core, move |core, org| async move { core.orgs().revoke_invitation(&org, &invitation_id).await })).await
    }

    /// `false`: aceptada, pero la sesión no se pudo renovar y hay que volver a
    /// entrar para verla.
    pub async fn accept_invitation(&self, invitation_id: String) -> Result<bool, CacError> {
        self.run(move |core| async move { Ok(core.orgs().accept_invitation(&invitation_id).await?) }).await
    }

    pub async fn decline_invitation(&self, invitation_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.orgs().decline_invitation(&invitation_id).await?) }).await
    }
}
