//! La lógica de cac que comparten todas sus apps.
//!
//! Una sola base para el escritorio, el móvil y el MCP: lo que decide algo
//! —la sesión, qué se pide al servidor, en qué día cae un vencimiento— vive
//! aquí, y cada plataforma sólo pinta y aporta lo suyo del sistema. El diseño
//! entero está en cac, en la página «Diseño · Core en Rust compartido».

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

pub mod account;
pub mod app_link;
pub mod browser_sign_in;
pub(crate) mod asked;
pub mod ansi;
pub mod image_zoom;
pub mod call_card;
pub mod channel_tabs;
pub mod collections;
pub mod chat;
pub mod comms;
pub mod coverage;
pub mod comms_text;
pub mod comms_wire;
pub mod counters;
pub mod dates;
pub mod device_sessions;
pub mod dm_group;
pub mod error;
pub mod package_download;
pub mod doc_edit;
pub mod editor_menu;
pub mod doc_header;
pub mod doc_links;
pub mod doc_manage;
pub mod doc_pages;
pub mod doc_reading;
pub mod doc_points;
pub mod doc_responses;
pub mod doc_share;
pub mod decisions;
pub mod docs;
pub mod incidents;
pub mod docs_panel;
pub mod repo_docs;
pub mod events;
pub mod file_crash;
pub mod goals;
pub mod message_to;
pub mod mywork;
pub mod nav;
pub mod notes;
pub mod notes_export;
pub mod node_channel;
pub mod alerts;
pub mod notice;
pub mod notice_prefs;
pub mod notice_sound;
pub mod org_admin;
pub mod org_basecamp;
pub mod org_github;
pub mod org_integrations;
pub mod org_skills;
pub mod telemetry_config;
pub mod linked_pc;
pub mod list_board;
pub mod org_meetings;
pub mod orgs;
pub mod live;
pub mod overview;
pub mod platform;
pub mod prefs;
pub mod prose;
pub mod request_links;
pub mod requests;
pub mod search;
pub mod server_summary;
pub mod session;
pub mod storage;
pub mod stream;
pub mod task;
pub mod texts;
pub mod tokens;
pub mod transport;
pub mod tree;
pub mod heic;
pub mod playback;
pub use heic::{heic_step, is_heic, jpeg_name, prepare_upload, HeicDecoder, HeicStep};
pub use file_crash::{open_failed_card, panic_card, CrashCard, Filed, PanicReport};
pub mod hue;
pub mod inbox;
pub mod inbox_peek;
pub mod tree_rows;
pub mod ring_tone;
pub mod call_chat;
pub mod call_lobby;
pub mod call_meeting;
pub mod call_recording;
pub mod voice_report;
pub mod voice;
pub mod voice_ring;
pub mod wall;
pub mod workspace;
pub mod zip;

use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use linked_pc::{LinkedPc, PcAccess, PcLinkState, PcLinkTicket, PcPhone};
pub use tokens::{all_scopes_selected, normalize_agent_name, toggle_all_scopes, toggle_scope, AgentNameProblem, CreatedToken, PersonalToken, TokenAgent, TokenScope, TokenValue, DEFAULT_TOKEN_NAME, TOKEN_SCOPES};
pub use device_sessions::{device_details, device_times, device_title, Device, DeviceSession};
pub use account::{check_new_password, check_sign_in, gate, FormCheck, Gate, PasswordChanged, MIN_PASSWORD};
pub use image_zoom::{wheel_factor, ArrowResult, Frame, ImageZoom, ZoomKey, ARROW_PAN, WHEEL_LINE_PIXELS, ZOOM_MAX, ZOOM_STEP};
pub use chat::{
    apply_reaction, around_label, edit_pieces, enter_sends, file_token, mention_token, message_body, message_to_send, picture_step, thread_lines, thread_pictures, thread_splice, BodyFile, Chat, ComposerToken, EditPiece, MessageBody,
    ThreadLine, ThreadLink, ThreadMessage, ThreadPicture, ThreadQuote, ThreadSplice, ThreadState, MESSAGE_MAX_CHARS, THREAD_PAGE,
};
pub use collections::{add_node, blank_folder, blank_request, delete_node, duplicate_request, edit_request, format_size, new_node_id, pretty_json, rename_node, sends_body, status_tone, toggle_folder, tree_rows as collection_rows, CollectionDetail, CollectionMeta, KeyValue, Node as CollectionNode, RequestEdit, SaveQueue as CollectionSaveQueue, StatusTone, TreeRow as CollectionRow, METHODS as HTTP_METHODS};
pub use call_card::{call_card, call_length, CallCard, CallFace, CallParticipant, CallSession};
pub use channel_tabs::{
    call_title, channel_tabs, guest_link, local_moment, recording_duration, row_meta, recording_file_name, search_page, search_path, tab_path, CallInvite, CallOccupant, ChannelTab, ChannelTabs,
    ChatLinkItem, ChatMediaItem, PagedTab, Recording, RecordingPlace, RecordingPolicy, TabItem, TabPage, TabShows, CALL_TITLE_MAX, GUEST_TTLS, SEARCH_PAGE,
};
pub use comms::{
    comms_panel, conversation_title, people_matching, resolve_conversation, step_to_unread, Channel, Comms, CommsPanel, PresenceWatch, CommsRow, CommsRows, CommsSection, CommsState,
    CommsViewer, Conversation, ConversationTitle,
};
pub use dm_group::{group_event_text, group_sheet, ClosedGroup, GroupEvent, GroupInfo, GroupMember, GroupMemberRow, GroupPerson, GroupSheet, GROUP_NAME_MAX_CHARS, GROUP_PEOPLE_MAX};
pub use comms_text::{call_id_in, list_time, mentions_a_call, preview_line, presence_title, quote_text, seen_recently, was_read, LastLine};
pub use comms_wire::{
    ChatFile, ChatLatest, ChatMessage, ChatMessageEvent, ChatUnread, DmMessage, DmMessageEvent, DmReadEvent, DmSummary, MessageAgent, MessageQuote, Person, PresenceChangedEvent, ReactionSummary,
    REACTION_EMOJIS, SYSTEM_KIND,
};
pub use counters::{count_badge, counted_label, rings_bell, Counters, CountersState, BELL_CAP, RAIL_CAP};
pub use dates::{date_and_time, due_day, due_state, short_date, today_in, zone_hint, DueState};
pub use doc_edit::{close_window_question, doc_editor_side_by_side, DocAsk, DocConflict, DocEdit, DocEditError, DocEditWhat, DocLeave, SIDE_BY_SIDE_FROM};
pub use doc_header::{changes_note_is_said, DocChangesRequested, DocHeader, DocInfo};
pub use node_channel::{channel_inherited_from, delivering_into, free_projects, ChannelRules, OpenedChannel};
pub use notes_export::{export_files, export_stem, fresh_export_dir, notes_export_folder, ExportFile, NotesExport, NOTES_EXPORT_ATTACHMENTS};
pub use notes::{note_link_target, note_rows, sync_page_titles, Note, NoteAsk, NoteAttachment, NoteConflict, NoteDetail, NoteEdit, NoteLeave, NoteLink, NoteProblem, NoteRow, NoteSearch, NoteTrash, NoteTrashItem, NoteTreeItem, Notes, NotesState};
pub use doc_points::{parse_points, point_chip, point_hash, DocPoint, PointWarning};
pub use doc_responses::{
    validate_member_reply, validate_roster, ConsensusAmend, ConsensusVote, MemberPoint, MemberPointMessage, MemberPoints, PointAttachment, PointAuthor, PointConsensus, PointWait, PublicPoint, SetPoint, ShareMode,
    ShareOptions, ShareSees,
};
pub use doc_share::{share_spaces, shared_doc_link, shares_in_space, DocShare, DocShares, OrgDocShare, DOC_SHARE_TTLS, WAIT_CHUNK_SECONDS};
pub use browser_sign_in::{challenge_of, pkce_pair, random_state, BrowserDevice, BrowserSignIn, Loopback, LoopbackError};
pub use app_link::{app_link, app_route, launch_landing, web_url, AppLink, Landing, LinkOpened};
pub use doc_links::{doc_link, heading_slug, DocJump, DocLink, DocLinkFailure};
pub use doc_pages::{DocBacklink, DocBacklinkRow, DocPage, DocPageCrumb, DocPageItem, DocPageLink, DocPageRow, DocPageView};
pub use doc_manage::{doc_share_message, drop_page_body, fold_diff, FoldedRow, move_targets, page_diff, share_title_and_link, DocPageVersion, MoveTarget, PageDiffKind, PageDiffLine, ShareDestination, ShareWhat};
pub use doc_reading::{decision_record_link, doc_active_entry, doc_headings, doc_pieces, DocEntryPlace, DocHeading, DocPiece, DocPieceEnd};
pub use docs_panel::{doc_index, DocIndex, DocIndexRow, DocTreeItem, DocTreeRow};
pub use repo_docs::{RepoDoc, RepoDocEntry, RepoDocsGroup};
pub use decisions::{toggle_link, DecisionDraft, LinkChoice, LinkKind};
pub use search::{search_ready, search_route, search_sections, snippet_parts, SearchHit, SearchKind, SearchResults, SearchRow, SearchSection, SnippetPart, SEARCH_MIN_CHARS};
pub use incidents::{IncidentCommit, IncidentDetail};
pub use docs::{doc_blocks, DecisionLinkRow, DocBlock, DecisionOrigin, DocDecision, DocSection, DocTab, DocTarget, Docs, DocsState, DOC_TABS, DOC_TEMPLATES};
pub use error::ApiError;
pub use events::{Listener, NoListener};
pub use mywork::{
    can_drop, work_board, BoardAssignee, BoardCard, BoardColumn, BoardPr, BoardTag, BoardStatus, DropVerdict, BAD_TRANSITION, COLUMN_MISSING,
    day_and_month, due_label, empty_reason, filter_options, in_scope, AssigneeOption, work_groups, DueLabel, FilterOptions, MyWork, MyWorkState, OpenTask,
    ScopeKind, TaskFilter, WorkGroup, WorkLens, WorkRow, WorkScope, NOBODY, PRIORITIES,
    today_refusal_phrase, today_sections, today_target, Brief, BriefCounts, BriefLine, BriefSections, TodayOpened, TodaySection, TodayTarget,
    TODAY_DOC_UNSAVED, TODAY_ORG_GONE,
};
pub use mywork::{
    calendar_chips, calendar_tone, day_detail_opens_up, day_title, lane_open_by_default, month_start, month_title, month_view, tone_is_high, unscheduled,
    week_start, week_title, week_view, weekday_name, CalendarChip, CalendarCursor, CalendarDay, CalendarView, CalendarWeek, MonthView,
    ToneCount, WeekSummary, WeekView, CALENDAR_TONES,
};
pub use alerts::{alert_for, org_line, AlertText, AlertVar, SystemAlert};
pub use notice_prefs::{pref_rows, DeliveryLog, Delivered, NotificationPrefs, PrefKey, PrefRow, PrefsHandle, PREF_KEYS};
pub use notice::{channel_notice, direct_notice, Announcement, NoticeKind, NoticeTarget, Notices, Viewer};
pub use inbox::{group_key_of, inbox_panel, link_target, time_ago, GroupTally, Inbox, InboxFeed, InboxGroup, InboxIcon, InboxItem, InboxPanel, InboxRow, InboxState, InboxTab, InboxTarget, InboxTone, INBOX_TABS};
pub use inbox_peek::{notice_message, peek_path, previews_wanted, quick_lines, row_preview, with_previews, PreviewWanted, QuickLine, PEEK_LIMIT};
pub use notice_sound::{render, tone_for, Chime, Tone, TONE_GAP};
pub use nav::{docs_reachable_from_scope, tree_click, Looking, NodeKind, TreeClick};
pub use hue::{hue_index, HUES};
pub use org_admin::{
    account_notice, can_manage_org, date_with_year, delete_org_confirmed, delete_org_phrase, invitation_deadline, member_face, members_matching, org_summary, org_tabs, space_access_text, space_cards,
    username_initials, valid_email, valid_team_zone, AccountLink, AccountNotice, AddOutcome, Invitation, OrgMember, OrgPatch, OrgTab, PersonHit, ReportProject, SpaceAccess, SpaceCard, SpaceFace, ORG_ROLES,
};
pub use org_github::{
    bare_refs_enabled, docs_line, linkable_spaces, looks_like_repo, repo_suggestions, repo_visible, shown_repos, workflow_choices, GitHubInstallation, GitHubRepo, GitHubStatus, GitHubUnbound,
    RepoChange, RepoWorkflow,
};
pub use server_summary::{server_summary, ServerSummary};
pub use org_basecamp::{assignable_members, ordered_projects, unmatched_people, BasecampAvailable, BasecampLinked, BasecampPerson, BasecampStatus};
pub use telemetry_config::{form_errors as telemetry_form_errors, from_form as telemetry_from_form, leaf_paths as telemetry_leaf_paths, path_suggestions as telemetry_path_suggestions, to_form as telemetry_to_form, ConfigForm as TelemetryForm, FormError as TelemetryFormError, TelemetryConfig};
pub use org_integrations::{inbox_lists, list_path, lists_by_space, ListPath, ProjectForm, ProjectPatch};
pub use org_skills::{
    can_write_org_skills, filter_org_skills, slugify_skill_name, validate_skill_file_path, validate_skill_input, validate_skill_slug, OrgSkillDecisionCandidate, OrgSkillDecisionRef, OrgSkillDetail, OrgSkillFile, OrgSkillInput, OrgSkillSummary, OrgSkillVersionSummary, OrgSkills, OrgSkillsState,
};
pub use goals::{
    budget_line, budget_percent, can_offer_activate, holder, not_ready_phrase, holder_line, is_live, lease_line, ordered, piece_state, piece_state_phrase, pr_line, progress_line, status_phrase, usd, verdict_failed, verdict_line, Goal,
    GoalDetail, GoalEntry, GoalPiece, GoalProgress, Goals, Holder, PieceBlocker, PieceClaim, PiecePr, PieceState, SpaceGoals,
};
pub use list_board::{ListBoardData, ListHead, MovePlan};
pub use org_meetings::{
    agenda_month, AgendaDay, AgendaItem, AgendaMonth, MeetingOccurrence, default_meeting_zone, dual_time, hour_in, is_zone, local_zone_name, meeting_preview, meeting_when, next_ring, normalized_wall_time, readable_rule, readable_weekdays, reached, toggled_exclusion, wall_time_today,
    all_zones, zone_city, zone_groups, zone_label, zone_offset, ZoneGroups, ZoneOption, Freq, Meeting, MeetingDraft, MeetingForm, MeetingRoom, MeetingWhen, ALL_DAYS, WEEK_ORDER, WORKWEEK,
};
pub use orgs::{initials, org_hint, Organization, Orgs, OrgsState};
pub use live::{handoff_line, live_card, pin_id_for, pin_link, LiveCard, LiveRow, PinCounts, PinKind, Pinned, WorkingClaim};
pub use overview::{
    is_open_report, long_date, overview_view, Figure, InfraCard, Overview, OverviewList, OverviewReport, OverviewRow, OverviewState, OverviewView, UnreadCard, UnreadRow,
};
pub use wall::{
    audience_label, audience_text, comment_meta, comments_label, edit_payload, post_detail_meta, post_meta, post_payload, NewPost, PostAudience, PostKind, Wall, WallComment, WallPermissions,
    WallAttachment, WallPost, WallState, POST_BODY_MAX, POST_COMMENT_MAX, POST_TITLE_MAX,
};
pub use platform::{
    agent_base, agent_update_outcome, platform_sections, server_edit_phrase, server_permissions, server_tab_label, server_tabs, servers_of, Agent, AgentAction, AgentIdentity, AgentInstallOutcome, AgentInstallPhase, AgentJob, AgentNote, AgentWait, AGENT_VERSION_LATEST, DeployableSummary, IncidentServerRef, IncidentSummary, ProvisioningRun, ServerOverview, ServerTab, AGENT_VERSION_DEPLOYS, AgentStream, Platform, PlatformSection, PlatformState, Server, ServerEditError, ServerField, ServerForm, ServerHealth, ServerKind, ServerPermissions,
    AGENT_TIMEOUT, PASS_MARGIN, PROBE_TIMEOUT, filter_services, LogLine, LogStatus, ServiceHealth, ServiceLogs, ServiceReplicas, SwarmService, LOG_LINES_KEPT, cpu_load, format_bytes, mem_load, stats_view, cert_warns, cluster_status, days_until, route_links, workloads_failing_first, ClusterBadge, ClusterStatus, Integration, IntegrationForm, INTEGRATION_KINDS, K8sCert, K8sDatastore, K8sGateway, K8sHealth, K8sHub, K8sNode, K8sRoute, K8sRoutes, K8sWorkload, CERT_WARN_DAYS, ContainerStats, Load, StatsColumn, StatsSort, StatsView, SwarmNode,
    append_rows, env_import_rows, env_of, envs_in, label_to_name, merge_build_args, ref_problems, valid_secret_name, valid_secret_ref, RefProblem, SecretRefRow, SecretRotation, SecretUsage, SecretsState,
    commit_pick, infer_owner_repo, repo_of_deployable, CommitPick, CommitRow, ci_notice_step, guess_environment, is_sha, repo_from_image, runs_commit, short_ref, short_service_name, uses_short_sha, CiKey, CiNotify, DeployStatus, Deployable, DeployableSettings, Deployment, DeploysState, ImageBuild, NewDeployable, RepoCommit, AGENT_VERSION_BUILDS, AGENT_VERSION_MIGRATES, LIST_PREVIEW, SECRETS_ENTRYPOINT_SNIPPET,
};
pub use platform::activity::*;
pub use platform::users::*;
pub use platform::diagnostics::*;
pub use platform::provision::*;
pub use platform::provision_run::*;
pub use platform::{detect_databases, is_age_public_key, Backup, BackupEngine, BackupKind, BackupRecipient, BackupStatus, BackupTarget, BackupTargetForm, BackupsState, BackupsStatus, DetectedDatabase, DEFAULT_BACKUP_TIMEZONE};
pub use ansi::{ansi_spans, AnsiColor, AnsiSpan};
pub use prose::prose_for_painting;
pub use request_links::{link_segments, LinkSegment};
pub use requests::{
    because_line, build_answer, class_is_shadow, class_label, elsewhere_label, request_outcome, waiting_label, ActionRecord, AgentRequest, AnswerDraft, AuthorityRule, rule_change, rule_replacement, RuleChange, MisroutedReason, PolicyMode, RequestContext, RequestMisrouted, RequestAnswer, RequestBody, RequestFile, RequestFileSlot, RequestFilter, RequestKind, RequestOption, RequestPaging, RequestPerson, RequestScope, RequestStatus, RequestStatusFilter,
    RequestTask, Requests, RequestsElsewhere, RequestsState, Screenshot,
};
pub use prefs::{first_spoken, folds_panel, is_dark, mutes_call, opens_note_search, opens_search, rail_slot, unread_step, shortcut_text, KeysHeld, ThemePreference, WorkLayout};
pub use session::Session;
pub use tree::{
    can_edit_tree, clean_node_name, clean_space_key, MAX_SPACE_KEY, SPACE_COLORS, delete_notice, drop_body, find_list, list_step_body, node_menu, space_choices, tree_edit_phrase, DeleteNotice, DropWhere, NodeAction, TreeEditError, MAX_NODE_NAME,
};
pub use tree::{doc_key, find_folder, list_pinned_line, folder_list_ids, node_name, DocMark, FolderTree, ListSummary, SpacePerson, SpaceTree, Tree, TreeState};
pub use tree_rows::{filter_tree, tree_rows, tree_rows_matching, TreeRow};
pub use storage::{FileStorage, Storage};
pub use stream::{backoff, parse_frame, Connection, ConnectionState, FrameBuffer, ServerEvent, Stream};
pub use coverage::{coverage_sheet, CoverageBlock, CoverageRow, CoverageSheet};
pub use task::{LinkRelation, LinkTarget, SheetLink, SheetLinkGroup, SheetLinks};
pub use task::{
    can_transition, canonical_priority, canonical_status, clean_verdict_block, due_instant, flow_for, new_task_body, open_subtasks_block, patch_body,
    status_refusal, status_refusal_phrase, NEEDS_CLEAN_VERDICT, SUBTASKS_OPEN,
    AgentSignature, CommentAuthor, DecisionRef, DocPageHit, DueChange, Flow, GitSummary, NewTask, OutboundMessage, ReleaseRef, StatusOption, Task,
    TaskAttachment, TaskBlocker, TaskCard, TaskComment, CoverageSection, CoverageTask, DocCoverage, TaskDetail, TaskDocLink, TaskDocPage, TaskGitLink, TaskGitLinks, TaskPatch,
    TaskAgent, TaskState, TaskStatus, TaskTag, Tasks, UserSummary,
};
pub use task::{attachment_fits, attachment_path, citation, file_citation, image_type, is_image, multipart, named_image, safe_file_name, size_label, thumbnail_size,
    with_citation, with_citation_of, Cited, Picture,
    MAX_ATTACHMENT_BYTES, THUMBNAIL_MAX_HEIGHT, THUMBNAIL_MAX_WIDTH,
};
pub use task::{destinations, drafted, Destination, Destinations, TaskDraft};
pub use task::{
    comment_placeholder, mention_link, mention_matches, mention_query, mentioned_user, mentions_allowed, offered_mentions, with_mention,
    mention_closed, mention_highlighted, mention_mark_kept, mention_menu, mention_moved, MentionEdit, MentionMark, MentionMenu, MentionPerson, MentionQuery,
};
pub use task::{compose, continue_list, ComposeAction, ComposeEdit};
pub use editor_menu::{card_links, link_apply, link_markdown, menu_trigger, own_paragraph, page_links, subpage_link, slash_apply, slash_rows, MenuKind, MenuKinds, MenuLink, MenuTrigger, SlashCommand, SlashRow, MENU_LIMIT};
pub use task::{agent_choices, assignee_choices, AgentChoice, retitled, shown_name, tag_choices, tag_color_for, title_line, Choice, MAX_TAG_NAME, TAG_PALETTE};
pub use task::{
    append_doc_page_link, canonical_doc_page_url, description_links_page, doc_links_allowed, doc_page_search_route,
    remove_doc_page_link, safe_external_url, sheet_doc_pages, sheet_outbound_messages, SheetDocPage, SheetOutboundMessage,
};
pub use task::{reaches_no_one, decision_href, describe_agent, reported_rows, sheet_decisions, telemetry_view, ReportedRow, SheetDecision, TelemetryLine, TelemetryView, can_change_comment, is_agent_note, says_something, task_sheet, task_sheet_with_access, SheetActivity, SheetBlocker, SheetComment, SheetFile, SheetSubtask, SheetTag, StatusChoice, TaskSheet};
pub use texts::{error_key, error_phrase, pick_locale, strip_tags, text, text_count, text_count_unit, text_with, Locale};
pub use transport::Reply;
pub use ring_tone::{render_ring, ring_cycle, RingTone};
pub use call_chat::{chat_space, chat_tabs, has_chat, shown_tab, CallChat, CallChatTab, CallMessage};
pub use call_meeting::{is_guest_identity, MovedInvite};
pub use call_lobby::{lobbies_for, GuestKnock, MeetingLobby, WaitingGuest};
pub use call_recording::{already_started_phrase, can_record, consent_question, name_in_room, recording_banner_shown, recording_error_phrase, started_notice, stop_question, ConsentQuestion, RecordingNote, StopQuestion};
pub use voice_report::{AudioDraft, AudioSnapshot, InputFormatSnapshot};
pub use voice_ring::{ring_clock, ring_tone_now};
pub use voice::{
    disconnect_reason, join_names, DeviceChoices, person_initials, voice_error_phrase, voice_layout, voice_room_name, voice_status, voice_tiles, Publishing, ScreenSource, ScreenSources, StageItem, VideoSource, VoiceFocus, VoiceLayout, VoiceTile, IncomingRing, MeetToken, MeetingStart, MovedCall, OccupancyWatch, OutgoingRing, Voice, VoiceCaller, VoiceEngine, VoiceError, VoiceEvent, VoiceFuture,
    VoicePeer, VoicePhase, VoiceRecording, VoiceState, VoiceToken,
};
pub use zip::{
    attachment_url_path, classify_zip_entry, filter_zip_entries, format_zip_bytes, is_zip_attachment, is_zip_file, markdown_link_label, safe_zip_download_name, zip_entry_path, zip_listing_path, ZipArchiveListing, ZipEntryClassification, ZipEntryInfo, ZipEntryKind, ZipTextPreview, ZIP_TEXT_PREVIEW_LIMIT_BYTES,
};

/// Con qué servidor habla el core y cómo se presenta.
#[derive(Debug, Clone)]
pub struct Config {
    /// Sin barra final: `https://cac.guz-studio.dev`.
    pub base_url: String,
    /// Qué cliente es, tal como lo espera el login (`desktop`, `web`). El
    /// servidor decide con eso qué rutas le abre.
    pub client: Option<String>,
    /// What this client says it is, for the owner's list of devices.
    pub device: Option<Device>,
    /// El plazo de cada petición.
    pub request_timeout: Duration,
    /// Cuánto vale por reciente un documento que se acaba de leer: al
    /// volver a la ventana no se vuelve a pedir si se leyó hace menos.
    pub doc_fresh_for: Duration,
    /// Cuánto silencio aguanta el stream de eventos antes de darlo por
    /// muerto. El servidor manda un ping cada 25 s: dos sin llegar.
    pub stream_silence: Duration,
    /// La primera espera antes de reintentar el stream; crece hasta treinta
    /// veces esto.
    pub stream_backoff: Duration,
    /// Cuánto puede faltar el stream antes de avisar a quien mira. Menos que
    /// esto es una reconexión de las normales.
    pub stream_grace: Duration,
    /// Cada cuánto se pregunta quién anda por la voz de los canales, mientras
    /// alguien lo mira.
    pub voice_presence_every: Duration,
    /// How often the people list and the direct conversations are re-read
    /// while Communication is on screen, so presence dots stay current.
    pub comms_presence_every: Duration,
    /// Cuánto suena un timbre que sale antes de rendirse. **Tiene que
    /// coincidir con `service.TimbreTTL` del backend**, que pone el
    /// `expiresAt` del que entra.
    pub ring_for: Duration,
    /// Cada cuánto se leen los recursos de un servidor mientras se mira su
    /// pestaña.
    pub stats_every: Duration,
    /// Cuánto espera la app a que vuelva el navegador al entrar con él.
    /// **Tiene que coincidir con `domain.DesktopSignInTTL` del backend**:
    /// pasado eso, el pedido ya no se puede aprobar.
    pub browser_sign_in_for: Duration,
    /// Poll interval for provisioning requests while the Provisioning tab is open.
    pub provision_poll_every: Duration,
}

impl Config {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client: None,
            device: None,
            request_timeout: Duration::from_secs(12),
            doc_fresh_for: Duration::from_secs(5),
            stream_silence: Duration::from_secs(60),
            stream_backoff: Duration::from_secs(1),
            stream_grace: Duration::from_secs(45),
            voice_presence_every: Duration::from_secs(15),
            comms_presence_every: Duration::from_secs(60),
            ring_for: Duration::from_secs(20),
            stats_every: Duration::from_secs(5),
            browser_sign_in_for: Duration::from_secs(10 * 60),
            provision_poll_every: Duration::from_secs(5),
        }
    }
}

/// El core. Uno por proceso; clonarlo es barato y todos los clones son el
/// mismo.
#[derive(Clone)]
pub struct Core {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) config: Config,
    pub(crate) http: reqwest::Client,
    pub(crate) storage: Arc<dyn Storage>,
    pub(crate) listener: Arc<dyn Listener>,
    pub(crate) held: Mutex<Option<session::Held>>,
    /// See `asked.rs`.
    pub(crate) visit: std::sync::atomic::AtomicU64,
    /// El turno para renovar la sesión: ver `Core::refresh`.
    pub(crate) refreshing: tokio::sync::Mutex<()>,
    pub(crate) my_work: Mutex<MyWorkState>,
    /// On which local day the brief was last asked for, and whose the brief
    /// on hand is: see `MyWork::load_brief`.
    pub(crate) brief_asked_on: Mutex<Option<chrono::NaiveDate>>,
    pub(crate) brief_owner: Mutex<Option<String>>,
    pub(crate) orgs: Mutex<OrgsState>,
    pub(crate) org_skills: Mutex<org_skills::OrgSkillsState>,
    pub(crate) org_skills_turn: std::sync::atomic::AtomicU64,
    pub(crate) org_skills_detail_turn: std::sync::atomic::AtomicU64,
    pub(crate) tree: Mutex<TreeState>,
    pub(crate) docs: Mutex<DocsState>,
    pub(crate) notes: Mutex<notes::NotesData>,
    /// Cuándo se leyó del servidor el documento abierto: ver
    /// `Docs::came_back`.
    pub(crate) doc_read_at: Mutex<Option<std::time::Instant>>,
    /// Cuántos guardados de documentación han salido bien: una lectura que
    /// se pidió antes de uno y llega después trae lo de antes, y no cuenta.
    pub(crate) doc_saves: std::sync::atomic::AtomicU64,
    pub(crate) task: Mutex<TaskState>,
    pub(crate) counters: Mutex<counters::CountersData>,
    /// Cuántas veces se ha pedido volver a contar cada cosa: ver
    /// `Counters::reload_soon`.
    pub(crate) counter_reloads: [std::sync::atomic::AtomicU64; counters::SOURCES],
    pub(crate) comms: Mutex<comms::CommsData>,
    /// Cuántas veces se ha pedido volver a traer las últimas líneas de los
    /// canales: ver `Comms::reload_soon`.
    pub(crate) comms_reloads: std::sync::atomic::AtomicU64,
    pub(crate) chat: Mutex<chat::ChatData>,
    pub(crate) notices: Mutex<notice::NoticeData>,
    pub(crate) prefs: Mutex<notice_prefs::PrefsData>,
    pub(crate) inbox: Mutex<inbox::InboxData>,
    /// Cuántas veces se ha pedido volver a traer la bandeja: ver
    /// `Inbox::reload_soon`.
    pub(crate) inbox_reloads: std::sync::atomic::AtomicU64,
    pub(crate) requests: Mutex<requests::RequestsData>,
    pub(crate) wall: Mutex<wall::WallData>,
    pub(crate) overview: Mutex<overview::OverviewData>,
    /// Cuántas lecturas del resumen se han pedido: la que llega después de
    /// otra más nueva no pisa a ésta.
    pub(crate) overview_reads: std::sync::atomic::AtomicU64,
    /// Cuántas veces se ha pedido releer el resumen: ver
    /// `Overview::server_event`.
    pub(crate) overview_reloads: std::sync::atomic::AtomicU64,
    /// Cuál de las aperturas de una conversación es la vigente: ver
    /// `Chat::open`.
    pub(crate) chat_turn: std::sync::atomic::AtomicU64,
    /// Cuántas veces se ha pedido releer la conversación: ver
    /// `Chat::refresh_soon`.
    pub(crate) chat_reloads: std::sync::atomic::AtomicU64,
    /// Cuántas lecturas de la conversación se han pedido: ver
    /// `Chat::refresh`.
    pub(crate) chat_reads: std::sync::atomic::AtomicU64,
    pub(crate) connection: Mutex<ConnectionState>,
    /// Qué stream de eventos es el vigente: ver `Stream::current`.
    pub(crate) stream_turn: std::sync::atomic::AtomicU64,
    /// Cuántas recargas de «Mi trabajo» se han pedido: la que espera su
    /// respiro sólo carga si sigue siendo la última.
    pub(crate) my_work_reloads: std::sync::atomic::AtomicU64,
    pub(crate) my_work_turn: std::sync::atomic::AtomicU64,
    pub(crate) my_work_loading_key: Mutex<Option<(u64, String)>>,
    pub(crate) voice: Mutex<voice::VoiceData>,
    /// Qué entrada a una sala es la vigente: ver `Voice::join_channel`.
    pub(crate) voice_turn: std::sync::atomic::AtomicU64,
    /// Qué ronda de preguntas por la ocupación es la vigente.
    pub(crate) occupancy_turn: std::sync::atomic::AtomicU64,
    /// Which round of Communication presence polling is the current one.
    pub(crate) presence_turn: std::sync::atomic::AtomicU64,
    /// Qué timbre que sale es el vigente: su reloj sólo lo rinde si lo es.
    pub(crate) ring_turn: std::sync::atomic::AtomicU64,
    /// Qué carga del chat de la llamada es la vigente: una respuesta que
    /// vuelve después de otra más nueva no pisa la lista.
    pub(crate) call_chat_turn: std::sync::atomic::AtomicU64,
    pub(crate) platform: Mutex<platform::PlatformData>,
    /// Pone en fila los cambios de Plataforma con su aviso: ver
    /// `Platform::change`.
    pub(crate) platform_order: Mutex<()>,
    /// Los pases para hablar con los agentes, por servidor: ver
    /// `platform::agent`.
    pub(crate) agent_passes: Mutex<platform::agent::AgentPasses>,
}

impl Core {
    /// Arranca con la sesión que hubiera guardada.
    pub fn new(
        config: Config,
        storage: Arc<dyn Storage>,
        listener: Arc<dyn Listener>,
    ) -> Result<Self, ApiError> {
        let core = Self {
            inner: Arc::new(Inner {
                config,
                http: transport::new_client()?,
                storage,
                listener,
                held: Mutex::new(None),
                visit: std::sync::atomic::AtomicU64::new(0),
                refreshing: tokio::sync::Mutex::new(()),
                my_work: Mutex::new(MyWorkState::default()),
                brief_asked_on: Mutex::new(None),
                brief_owner: Mutex::new(None),
                orgs: Mutex::new(OrgsState::default()),
                org_skills: Mutex::new(org_skills::OrgSkillsState::default()),
                org_skills_turn: std::sync::atomic::AtomicU64::new(0),
                org_skills_detail_turn: std::sync::atomic::AtomicU64::new(0),
                tree: Mutex::new(TreeState::default()),
                docs: Mutex::new(DocsState::default()),
                notes: Mutex::new(notes::NotesData::default()),
                doc_read_at: Mutex::new(None),
                doc_saves: std::sync::atomic::AtomicU64::new(0),
                task: Mutex::new(TaskState::default()),
                counters: Mutex::new(counters::CountersData::default()),
                counter_reloads: Default::default(),
                comms: Mutex::new(comms::CommsData::default()),
                comms_reloads: std::sync::atomic::AtomicU64::new(0),
                chat: Mutex::new(chat::ChatData::default()),
                notices: Mutex::new(notice::NoticeData::default()),
                prefs: Mutex::new(notice_prefs::PrefsData::default()),
                inbox: Mutex::new(inbox::InboxData::default()),
                inbox_reloads: std::sync::atomic::AtomicU64::new(0),
                requests: Mutex::new(requests::RequestsData::default()),
                wall: Mutex::new(wall::WallData::default()),
                overview: Mutex::new(overview::OverviewData::default()),
                overview_reads: std::sync::atomic::AtomicU64::new(0),
                overview_reloads: std::sync::atomic::AtomicU64::new(0),
                chat_turn: std::sync::atomic::AtomicU64::new(0),
                chat_reloads: std::sync::atomic::AtomicU64::new(0),
                chat_reads: std::sync::atomic::AtomicU64::new(0),
                connection: Mutex::new(ConnectionState::default()),
                stream_turn: std::sync::atomic::AtomicU64::new(0),
                my_work_reloads: std::sync::atomic::AtomicU64::new(0),
                my_work_turn: std::sync::atomic::AtomicU64::new(0),
                my_work_loading_key: Mutex::new(None),
                voice: Mutex::new(voice::VoiceData::default()),
                voice_turn: std::sync::atomic::AtomicU64::new(0),
                occupancy_turn: std::sync::atomic::AtomicU64::new(0),
                presence_turn: std::sync::atomic::AtomicU64::new(0),
                ring_turn: std::sync::atomic::AtomicU64::new(0),
                call_chat_turn: std::sync::atomic::AtomicU64::new(0),
                platform: Mutex::new(platform::PlatformData::default()),
                platform_order: Mutex::new(()),
                agent_passes: Mutex::new(platform::agent::AgentPasses::default()),
            }),
        };
        let held = core.load_held();
        *core.inner.held.lock().expect("held lock") = held;
        core.my_work().restore_preferences();
        core.orgs().restore();
        core.comms().restore();
        Ok(core)
    }
}

#[cfg(test)]
mod tests {
    /// Las dependencias que declara el manifiesto, por su nombre.
    fn dependency_names(manifest: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut in_dependencies = false;
        for line in manifest.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                // También `[target.'cfg(…)'.dependencies]` y `[dev-dependencies]`:
                // una interfaz que sólo se enlaza en una plataforma o en las
                // pruebas sigue siendo una interfaz dentro del core.
                in_dependencies = line.trim_end_matches(']').ends_with("dependencies");
                continue;
            }
            if !in_dependencies || line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((name, _)) = line.split_once('=') {
                names.push(name.trim().trim_matches('"').to_string());
            }
        }
        names
    }

    /// El core no enlaza ninguna interfaz.
    ///
    /// Es lo que lo hace compartible: con `tauri` o `gtk` dentro dejaría de
    /// compilar para Android, y el día que el escritorio cambie de interfaz se
    /// llevaría la lógica detrás. Nada más lo avisaría hasta ese día.
    #[test]
    fn the_core_depends_on_no_ui() {
        const UI: [&str; 7] = ["tauri", "wry", "tao", "gtk", "webkit", "gpui", "objc2"];
        let names = dependency_names(include_str!("../Cargo.toml"));
        let offending: Vec<&String> = names
            .iter()
            .filter(|name| UI.iter().any(|ui| name.starts_with(ui)))
            .collect();
        assert!(offending.is_empty(), "el core no puede depender de {offending:?}");
    }

    /// El lector de arriba ve de verdad las dependencias: sin esto, uno que no
    /// encontrara ninguna daría la prueba anterior por buena para siempre.
    #[test]
    fn the_manifest_reader_finds_dependencies() {
        let manifest = "[package]\nname = \"x\"\n\n[dependencies]\n# nota\nserde = \"1\"\n\
                        tauri = { version = \"2\" }\n\n[target.'cfg(unix)'.dependencies]\ngtk = \"0.18\"\n";
        assert_eq!(dependency_names(manifest), ["serde", "tauri", "gtk"]);
    }
}
