//! Every answer of the server with nothing in it, read by the type that reads it.
//!
//! Go writes a nil slice as `null`, and a row of a list may bring one too. What
//! they look like is written by Go (`empty_answers_contract_test.go`).

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use serde_json::Value;

fn reads<T: DeserializeOwned>(shape: &Value) -> Option<String> {
    serde_json::from_value::<T>(shape.clone()).err().map(|error| error.to_string())
}

/// Breakage it catches: a list of the server that is `null` when empty, in a
/// type that only takes `[]`. To read a new answer, add its type here and in
/// the test of Go.
#[test]
fn every_empty_answer_of_the_server_is_read() {
    let written: Value = serde_json::from_str(include_str!("../tests/fixtures/empty_answers.json")).unwrap();
    type Reader = fn(&Value) -> Option<String>;
    #[rustfmt::skip]
    let readers: &[(&str, Reader)] = &[
        ("AccountLinkInfo", reads::<crate::org_admin::AccountLink>),
        ("ActionRecordView", reads::<crate::requests::ActionRecord>),
        ("ActivityPage", reads::<crate::activity::ActivityPage>),
        ("AgentTokenResponse", reads::<crate::platform::install::AgentIdentity>),
        ("AuthorityRuleView", reads::<crate::requests::AuthorityRule>),
        ("Backup", reads::<crate::platform::backups::Backup>),
        ("BackupRecipient", reads::<crate::platform::backups::BackupRecipient>),
        ("BackupTarget", reads::<crate::platform::backups::BackupTarget>),
        ("BasecampAvailableProject", reads::<crate::org_basecamp::BasecampAvailable>),
        ("BasecampLink", reads::<crate::org_basecamp::BasecampLinked>),
        ("BasecampPerson", reads::<crate::org_basecamp::BasecampPerson>),
        ("BasecampStatus", reads::<crate::org_basecamp::BasecampStatus>),
        ("BoardResponse", reads::<crate::list_board::ListBoardData>),
        ("BriefView", reads::<crate::mywork::Brief>),
        ("CIKeyResponse", reads::<crate::platform::deploys::CiKey>),
        ("CallInviteResponse", reads::<crate::channel_tabs::CallInvite>),
        ("CallMessageResponse", reads::<crate::call_chat::CallMessage>),
        ("CallSessionResponse", reads::<crate::call_card::CallSession>),
        ("ChatLatest", reads::<crate::comms_wire::ChatLatest>),
        ("ChatMessageResponse", reads::<crate::comms_wire::ChatMessage>),
        ("ChatUnread", reads::<crate::comms_wire::ChatUnread>),
        ("CollectionDetailResponse", reads::<crate::collections::CollectionDetail>),
        ("CollectionListItem", reads::<crate::collections::CollectionMeta>),
        ("DMGroupInfo", reads::<crate::dm_group::GroupInfo>),
        ("DMMessageResponse", reads::<crate::comms_wire::DmMessage>),
        ("DMSummary", reads::<crate::comms_wire::DmSummary>),
        ("Deployable", reads::<crate::platform::deploys::Deployable>),
        ("DeployableSecretRef", reads::<crate::platform::secret_refs::SecretRefRow>),
        ("Deployment", reads::<crate::platform::deploys::DeploymentWithLog>),
        ("DeploymentSummary", reads::<crate::activity::Deployment>),
        ("DeviceSession", reads::<crate::device_sessions::DeviceSession>),
        ("DocCoverage", reads::<crate::task::DocCoverage>),
        ("DocPageHit", reads::<crate::task::DocPageHit>),
        ("DocPageTreeItem", reads::<crate::doc_pages::DocPageItem>),
        ("DocPageVersion", reads::<crate::doc_manage::DocPageVersion>),
        ("DocPageView", reads::<crate::doc_pages::DocPageView>),
        ("DocSectionHit", reads::<crate::decisions::DocSectionHit>),
        ("DocShareResponse", reads::<crate::doc_share::DocShare>),
        ("EffectiveConfig", reads::<crate::platform::provision::EffectiveConfig>),
        ("GitHubRepo", reads::<crate::org_github::GitHubRepo>),
        ("GitHubStatusResponse", reads::<crate::org_github::GitHubStatus>),
        ("GoalDetail", reads::<crate::goals::GoalDetail>),
        ("GoalSummary", reads::<crate::goals::Goal>),
        ("ImageBuild", reads::<crate::platform::deploys::ImageBuild>),
        ("IntegrationResponse", reads::<crate::platform::k8s::Integration>),
        ("InvitationResponse", reads::<crate::org_admin::Invitation>),
        ("K8sHealth", reads::<crate::platform::k8s::K8sHealth>),
        ("K8sRoutesResponse", reads::<crate::platform::k8s::K8sRoutes>),
        ("MeetTokenResponse", reads::<crate::voice::MeetToken>),
        ("MeetingOccurrence", reads::<crate::org_meetings::MeetingOccurrence>),
        ("MeetingResponse", reads::<crate::org_meetings::Meeting>),
        ("MemberPoint", reads::<crate::doc_responses::MemberPoint>),
        ("MemberPointMessage", reads::<crate::doc_responses::MemberPointMessage>),
        ("MemberPoints", reads::<crate::doc_responses::MemberPoints>),
        ("MemberResponse", reads::<crate::org_admin::OrgMember>),
        ("Note", reads::<crate::notes::Note>),
        ("NoteExport", reads::<crate::notes_export::ExportPayload>),
        ("NoteTrashItem", reads::<crate::notes::NoteTrashItem>),
        ("NoteTreeItem", reads::<crate::notes::NoteTreeItem>),
        ("NotificationFeed", reads::<crate::inbox::InboxFeed>),
        ("NotificationPrefs", reads::<crate::notice_prefs::NotificationPrefs>),
        ("OpenTask", reads::<crate::mywork::OpenTask>),
        ("OrgDocShareResponse", reads::<crate::doc_share::OrgDocShare>),
        ("OrgSkillDetail", reads::<crate::org_skills::OrgSkillDetail>),
        ("OrgSkillSummary", reads::<crate::org_skills::OrgSkillSummary>),
        ("OrganizationResponse", reads::<crate::orgs::Organization>),
        ("PackageResponse", reads::<crate::platform::provision::ProvisioningPackage>),
        ("PasskeyInfo", reads::<crate::passkeys::Passkey>),
        ("PinView", reads::<crate::live::Pinned>),
        ("PointWait", reads::<crate::doc_responses::PointWait>),
        ("PostDetailResponse", reads::<crate::wall::WallPost>),
        ("PostPage", reads::<crate::wall::Page>),
        ("ProvisioningRequestResponse", reads::<crate::platform::provision::ProvisioningRequest>),
        ("ProvisioningRunResponse", reads::<crate::platform::detail::ProvisioningRun>),
        ("RecordingPolicy", reads::<crate::channel_tabs::RecordingPolicy>),
        ("RecordingResponse", reads::<crate::channel_tabs::Recording>),
        ("RepoCommit", reads::<crate::platform::deploys::RepoCommit>),
        ("RepoDocResponse", reads::<crate::repo_docs::RepoDoc>),
        ("RepoDocsGroup", reads::<crate::repo_docs::RepoDocsGroup>),
        ("RepoWorkflow", reads::<crate::org_github::RepoWorkflow>),
        ("ReportListResult", reads::<crate::overview::ReportPage>),
        ("ReportProjectResponse", reads::<crate::org_admin::ReportProject>),
        ("RequestView", reads::<crate::requests::AgentRequest>),
        ("SearchResults", reads::<crate::search::SearchResults>),
        ("SecretRotationResponse", reads::<crate::platform::secret_refs::SecretRotation>),
        ("ServerConfigSummary", reads::<crate::platform::provision::ServerConfigSummary>),
        ("ServerResponse", reads::<crate::platform::servers::Server>),
        ("ServerTemplateResponse", reads::<crate::platform::provision::ServerTemplate>),
        ("Session", reads::<crate::session::Session>),
        ("ShareInfo", reads::<crate::collections::CollectionShare>),
        ("SpaceTree", reads::<crate::tree::SpaceTree>),
        ("Item", reads::<crate::task::Task>),
        ("TaskAgent", reads::<crate::task::TaskAgent>),
        ("TaskDetail", reads::<crate::task::TaskDetail>),
        ("TaskStatus", reads::<crate::task::TaskStatus>),
        ("TaskTag", reads::<crate::task::TaskTag>),
        ("TelemetryDeviceDetail", reads::<crate::platform::diagnostics::DeviceDetail>),
        ("TokenResponse", reads::<crate::tokens::PersonalToken>),
        ("UpdateNoteResult", reads::<crate::notes::SaveResult>),
        ("UserResponse", reads::<crate::users::AdminUser>),
        ("UserSummary", reads::<crate::task::UserSummary>),
        ("VoiceTokenResponse", reads::<crate::voice::VoiceToken>),
        ("WaitingGuest", reads::<crate::call_lobby::WaitingGuest>),
        ("WorkingNow", reads::<crate::live::WorkingClaim>),
        ("ZipListing", reads::<crate::zip::ZipArchiveListing>),
        ("docResponse", reads::<crate::docs::DocAnswer>),
        ("incidentList", reads::<crate::incidents::Page>),
        ("noteDetail", reads::<crate::notes::NoteDetail>),
    ];
    let failures: Vec<String> = readers.iter().flat_map(|(name, read)| {
        let written = &written;
        ["empty", "one row"].iter().enumerate().filter_map(move |(at, shape)| Some((name, shape, read(&written[*name][at])?)))
    }).map(|(name, shape, error)| format!("{name} ({shape}): {error}")).collect();
    let named: BTreeSet<&str> = readers.iter().map(|(name, _)| *name).collect();
    assert_eq!(named, written.as_object().unwrap().keys().map(String::as_str).collect());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
