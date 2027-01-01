//! Channels, direct messages and the conversation in front.
//!
//! Two things to paint, [`CacCore::comms_view`] and [`CacCore::thread_view`],
//! each read at once and stamped with its visit: paint it only while it is the
//! visit of `workspace()`. Read them again on `Changed::Comms`,
//! `Changed::Thread`, `Changed::Counters`, and after each call here returns.
//!
//! A conversation is «in front» between [`CacCore::show_conversation`] and
//! [`CacCore::hide_conversation`]: only then is it kept up to date and marked
//! as read.
//!
//! Positions in a text are UTF-16 units, which is what Kotlin counts with.
//! Swift counts them as `String.utf16`.

use std::collections::HashMap;

use cac_core::{
    around_label, message_body, quote_text, thread_lines, thread_pictures, ChatDraft, CommsPanel, Conversation, ConversationTitle, GroupSheet, Locale, MentionEdit, MentionPerson, MessageBody, Person, Picture, SeatedAgent, ThreadLine, ThreadLink,
    ThreadMessage, ThreadPicture, REACTION_EMOJIS,
};

use cac_core::task::Question;

use crate::composer::units_in;
use crate::{CacCore, CacError};

/// The list of channels and direct conversations.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CommsView {
    pub visit: u64,
    pub org_id: Option<String>,
    pub panel: CommsPanel,
    /// Unread messages in all of them, for the tab. `None` while unknown.
    pub unread: Option<i64>,
    /// When the last line of each conversation was written, in milliseconds,
    /// by its space or conversation id: a phone writes hours its own way.
    pub sent_at: HashMap<String, i64>,
}

/// One message, with what surrounds it already decided.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ThreadRow {
    pub line: ThreadLine,
    /// When it was written, in milliseconds. `None` if it cannot be read.
    pub sent_at: Option<i64>,
    /// The text to read, and its pictures and files apart.
    pub body: MessageBody,
    /// The markdown as it was written, for copying.
    pub source: String,
}

/// What is being answered, above the composer.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ReplyTarget {
    pub author: String,
    pub text: String,
}

/// The conversation in front.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ThreadView {
    pub visit: u64,
    pub conversation: Option<Conversation>,
    pub title: Option<ConversationTitle>,
    /// Who else is around, for the header of a channel.
    pub around: Option<String>,
    /// Whether the channel is followed. `None` in a direct, or while unknown.
    pub followed: Option<bool>,
    /// From the oldest to the newest.
    pub rows: Vec<ThreadRow>,
    /// The pictures of the loaded messages, for swiping between them.
    pub pictures: Vec<ThreadPicture>,
    pub loading: bool,
    pub loading_older: bool,
    pub has_more: bool,
    pub failed: bool,
    pub older_failed: bool,
    /// Grows every time something new lands at the end.
    pub arrivals: u64,
    pub can_write: bool,
    pub mentions_allowed: bool,
    pub sending: bool,
    pub draft: ChatDraft,
    pub replying: Option<ReplyTarget>,
    /// It is a private group: [`CacCore::group_sheet`] has who is in it.
    pub group: bool,
    /// The group that was open and the person is no longer in, already said:
    /// go back to the list and show it. Then there is no conversation, and
    /// choosing another or [`CacCore::leave_conversation`] clears it. `None`
    /// after [`CacCore::leave_group`]: whoever left knows.
    pub closed: Option<String>,
}

/// Where a link of a message led.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LinkTarget {
    pub link: ThreadLink,
    /// The channel or direct it put in front, to show it.
    pub conversation: Option<Conversation>,
}

/// The number on the tab, ready to paint.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CommsBadge {
    pub visit: u64,
    pub badge: Option<String>,
}

/// The byte where that UTF-16 position is; the end if it is past it.
fn byte_at(text: &str, units: u32) -> usize {
    let mut seen = 0;
    for (at, c) in text.char_indices() {
        if seen >= units {
            return at;
        }
        seen += c.len_utf16() as u32;
    }
    text.len()
}

fn millis(iso: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(iso).ok().map(|at| at.timestamp_millis())
}

#[uniffi::export]
pub fn reaction_emojis() -> Vec<String> {
    REACTION_EMOJIS.iter().map(|emoji| emoji.to_string()).collect()
}

/// How many characters fit in the name of a group.
#[uniffi::export]
pub fn group_name_limit() -> u32 {
    cac_core::GROUP_NAME_MAX_CHARS
}

#[uniffi::export]
impl CacCore {
    /// `query` filters channels by name and people by user or name.
    pub fn comms_view(&self, query: String, locale: Locale) -> CommsView {
        let now = chrono::Local::now();
        let (visit, mut view) = self.within(|core| {
            core.at_once(|core| {
                let state = core.comms().state();
                let channels = state.channels.iter().filter_map(|channel| Some((channel.space_id.clone(), millis(&channel.last.as_ref()?.created_at)?)));
                let directs = state.directs.iter().filter_map(|direct| Some((direct.conversation_id.clone(), millis(direct.last_message_at.as_deref()?)?)));
                let sent_at = channels.chain(directs).collect();
                CommsView { visit: 0, org_id: state.org_id, panel: core.comms().panel(&query, locale, &now), unread: core.counters().state().comms, sent_at }
            })
        });
        view.visit = visit;
        view
    }

    pub fn comms_badge(&self) -> CommsBadge {
        let (visit, badge) = self.within(|core| core.at_once(|core| cac_core::count_badge(core.counters().state().comms, 99)));
        CommsBadge { visit, badge }
    }

    pub fn thread_view(&self, locale: Locale) -> ThreadView {
        let now = chrono::Local::now();
        let (visit, mut view) = self.within(|core| {
            core.at_once(|core| {
                let state = core.chat().state();
                let me = core.session().map(|session| session.id);
                let comms = core.comms().state();
                let channel = matches!(state.conversation, Some(Conversation::Channel { .. }));
                let draft = state.conversation.as_ref().map(|conversation| core.chat().draft(conversation)).unwrap_or_default();
                let lines = thread_lines(&state, me.as_deref(), locale, &now);
                let replying = draft.reply_to.as_deref().and_then(|id| {
                    let at = state.messages.iter().position(|message| message.id == id)?;
                    Some(ReplyTarget { author: lines[at].agent_name.clone().unwrap_or_else(|| lines[at].author.clone()), text: quote_text(&state.messages[at].body) })
                });
                let rows = lines
                    .into_iter()
                    .zip(&state.messages)
                    .map(|(line, message): (ThreadLine, &ThreadMessage)| {
                        // What cac says in a group comes without a body.
                        let (body, source) = match &line.event_text {
                            Some(said) => (MessageBody { text: said.clone(), ..MessageBody::default() }, said.clone()),
                            None => (message_body(&message.body, core.base_url()), message.body.clone()),
                        };
                        ThreadRow { line, sent_at: millis(&message.created_at), body, source }
                    })
                    .collect();
                ThreadView {
                    visit: 0,
                    title: cac_core::conversation_title(&comms, now.to_utc(), locale),
                    around: channel.then(|| around_label(&core.comms().around(now.to_utc()))).flatten(),
                    followed: comms.selected_followed,
                    pictures: thread_pictures(&state.messages, core.base_url()),
                    conversation: state.conversation,
                    rows,
                    loading: state.loading,
                    loading_older: state.loading_older,
                    has_more: state.has_more,
                    failed: state.failed,
                    older_failed: state.older_failed,
                    arrivals: state.arrivals,
                    can_write: state.can_write,
                    mentions_allowed: state.mentions_allowed,
                    sending: state.sending,
                    draft,
                    replying,
                    group: state.group,
                    closed: comms.closed_group.as_ref().and_then(|closed| closed.phrase(locale)),
                }
            })
        });
        view.visit = visit;
        view
    }

    /// The last line of each channel and which ones are followed, again.
    pub async fn reload_comms(&self) {
        self.run(|core| async move {
            core.counters().refresh().await;
            core.comms().load().await;
        })
        .await
    }

    /// Which channels there are, again: [`Self::reload_comms`] only asks for
    /// their last lines, and a channel comes from the tree of spaces.
    pub async fn reload_channels(&self) {
        self.run(|core| async move {
            if let Some(org_id) = core.orgs().state().current_org_id {
                core.tree().load(&org_id).await;
            }
            core.counters().refresh().await;
            core.comms().load().await;
        })
        .await
    }

    /// Puts that conversation in front. `false` if it is not one of this
    /// organization. Then [`Self::follow_conversation`], which reads it.
    pub fn front_conversation(&self, conversation: Conversation) -> bool {
        self.within(|core| {
            core.comms().enter();
            core.comms().select(conversation)
        })
    }

    /// Back to the list: nothing is read or marked until the next one. Then
    /// [`Self::follow_conversation`] here too.
    pub fn leave_conversation(&self) {
        self.within(|core| core.comms().leave())
    }

    /// Makes the thread the one of whatever is in front. It reads that when it
    /// runs, so the order in which two of these land does not matter.
    pub async fn follow_conversation(&self) {
        self.run(|core| async move { core.chat().follow().await }).await
    }

    pub async fn load_older(&self) {
        self.run(|core| async move { core.chat().load_older().await }).await
    }

    pub async fn retry_thread(&self) {
        self.run(|core| async move { core.chat().retry().await }).await
    }

    /// Whether the end of the conversation is in view: what arrives above it
    /// has not been seen.
    pub async fn thread_at_tail(&self, at_tail: bool) {
        self.run(move |core| async move { core.chat().at_tail(at_tail).await }).await
    }

    pub fn write_draft(&self, conversation: Conversation, text: String) {
        self.within(|core| core.chat().write_draft(conversation, text))
    }

    /// The conversations where something did not arrive.
    pub fn unsent_messages(&self) -> Vec<Conversation> {
        self.within(|core| core.chat().unsent())
    }

    pub fn draft(&self, conversation: Conversation) -> ChatDraft {
        self.within(|core| core.chat().draft(&conversation))
    }

    pub fn draft_reply(&self, conversation: Conversation, message_id: Option<String>) {
        self.within(|core| core.chat().draft_reply(conversation, message_id))
    }

    pub fn start_edit(&self, conversation: Conversation, message_id: String) {
        self.within(|core| core.chat().start_edit(conversation, message_id))
    }

    pub fn cancel_edit(&self, conversation: Conversation) {
        self.within(|core| core.chat().cancel_edit(conversation))
    }

    /// Sends what is in the composer, or saves the correction. If it fails the
    /// text stays, and calling again does not publish it twice.
    pub async fn send_draft(&self, conversation: Conversation) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.chat().send_draft(conversation).await?) }).await
    }

    /// Uploads a file and cites it at the end of the composer.
    pub async fn attach_to_draft(&self, conversation: Conversation, file_name: String, bytes: Vec<u8>) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.chat().attach_to_draft(conversation, file_name, bytes).await?) }).await
    }

    /// What to ask before [`Self::withdraw_message`].
    pub fn withdraw_question(&self, conversation: Conversation, locale: Locale) -> Question {
        self.within(|core| core.chat().withdraw_question(&conversation, locale))
    }

    pub async fn withdraw_message(&self, conversation: Conversation, message_id: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.chat().withdraw(conversation, message_id).await?) }).await
    }

    /// One of [`reaction_emojis`], on or off.
    pub async fn react(&self, conversation: Conversation, message_id: String, emoji: String, on: bool) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.chat().react(conversation, message_id, emoji, on).await?) }).await
    }

    /// Who to offer for the `@something` before the cursor, in a channel.
    pub fn mention_options(&self, conversation: Conversation, text: String, cursor: u32) -> Vec<MentionPerson> {
        let cursor = byte_at(&text, cursor) as u32;
        self.within(|core| core.chat().mention_menu(&conversation, &text, cursor, None)).map(|menu| menu.people).unwrap_or_default()
    }

    /// The text with that person mentioned where the `@something` was.
    pub fn insert_mention(&self, text: String, cursor: u32, person: MentionPerson) -> Option<MentionEdit> {
        let edit = cac_core::with_mention(&text, byte_at(&text, cursor), &person)?;
        let cursor = units_in(&edit.text[..edit.cursor as usize]);
        Some(MentionEdit { text: edit.text, cursor })
    }

    /// What a link in a message leads to, without going there.
    pub fn message_link(&self, href: String) -> ThreadLink {
        self.within(|core| core.chat().link(&href))
    }

    /// For [`ThreadLink::Place`]: the core puts it in front, and if it is a
    /// channel or a direct it is said which.
    pub async fn follow_message_link(&self, href: String) -> LinkTarget {
        self.run(|core| async move {
            let before = core.comms().state().selected;
            let link = core.chat().follow_link(&href).await;
            let conversation = core.comms().state().selected.filter(|now| matches!(link, ThreadLink::Place) && Some(now) != before.as_ref());
            LinkTarget { link, conversation }
        })
        .await
    }

    pub async fn message_picture(&self, path: String) -> Result<Picture, CacError> {
        self.run(|core| async move { Ok(core.chat().picture(&path).await?) }).await
    }

    /// Writes a file of a message to `target` as it arrives.
    pub async fn save_message_file(&self, path: String, target: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.chat().save_file(&path, std::path::Path::new(&target)).await?) }).await
    }

    pub async fn set_following(&self, space_id: String, on: bool) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.comms().set_following(&space_id, on).await?) }).await
    }

    /// The named agents that answer in that channel. Empty if it cannot be
    /// read: it is a note on the header, not the conversation.
    pub async fn seated_agents(&self, space_id: String) -> Vec<SeatedAgent> {
        self.run(|core| async move { core.seated_agents(&space_id).await.unwrap_or_default() }).await
    }

    /// Before offering who to write to. Then [`Self::people`].
    ///
    /// `false` if they could not be read. With [`Self::people`] empty, that is
    /// «it did not load», with a way to try again; `true` is «there is nobody
    /// else». What was read before stays, so with people to show, show them.
    pub async fn load_people(&self) -> bool {
        self.run(|core| async move { core.comms().load_people().await }).await
    }

    pub fn people(&self, query: String) -> Vec<Person> {
        self.within(|core| core.comms().people(&query))
    }

    /// The conversation with that person, new or the one there was.
    pub async fn open_conversation_with(&self, user_id: String) -> Result<Conversation, CacError> {
        self.run(|core| async move { Ok(Conversation::Direct { conversation_id: core.comms().open_with(&user_id).await? }) }).await
    }

    // ── Private groups ──────────────────────────────────────────────────
    //
    // A group is a `Conversation::Direct`: everything above works in it.

    /// Creates a group and puts it in front. Offer it only with
    /// `CommsPanel::offers_new_group`; who to choose from is [`Self::people`].
    pub async fn create_group(&self, name: String, user_ids: Vec<String>) -> Result<Conversation, CacError> {
        self.run(|core| async move { Ok(Conversation::Direct { conversation_id: core.comms().create_group(&name, user_ids).await? }) }).await
    }

    /// Before showing who is in a group. Then [`Self::group_sheet`], which is
    /// kept up to date: read it again on `Changed::Comms`.
    pub async fn load_group(&self, conversation_id: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.comms().load_group(&conversation_id).await?) }).await
    }

    pub fn group_sheet(&self, conversation_id: String, locale: Locale) -> Option<GroupSheet> {
        self.within(|core| core.comms().group_sheet(&conversation_id, locale))
    }

    /// Who can be added: needs [`Self::load_people`] and [`Self::load_group`].
    pub fn group_candidates(&self, conversation_id: String, query: String) -> Vec<Person> {
        self.within(|core| core.comms().group_candidates(&conversation_id, &query))
    }

    pub async fn rename_group(&self, conversation_id: String, name: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.comms().rename_group(&conversation_id, &name).await?) }).await
    }

    pub async fn add_to_group(&self, conversation_id: String, user_ids: Vec<String>) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.comms().add_to_group(&conversation_id, user_ids).await?) }).await
    }

    /// What to ask before [`Self::remove_from_group`].
    pub fn remove_from_group_question(&self, conversation_id: String, user_id: String, locale: Locale) -> Question {
        self.within(|core| core.comms().remove_from_group_question(&conversation_id, &user_id, locale))
    }

    /// Only where `GroupMemberRow::can_remove`.
    pub async fn remove_from_group(&self, conversation_id: String, user_id: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.comms().remove_from_group(&conversation_id, &user_id).await?) }).await
    }

    /// What to ask before [`Self::leave_group`].
    pub fn leave_group_question(&self, conversation_id: String, locale: Locale) -> Question {
        self.within(|core| core.comms().leave_group_question(&conversation_id, locale))
    }

    /// If it was in front there is no conversation when it returns: go back to
    /// the list.
    pub async fn leave_group(&self, conversation_id: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.comms().leave_group(&conversation_id).await?) }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breakages it catches: a cursor counted in bytes (an accent moves it) or
    /// in characters (an emoji does).
    #[test]
    fn positions_are_counted_as_kotlin_counts_them() {
        let text = "añ🎉x";
        assert_eq!([0, 1, 2, 4, 5, 9].map(|units| byte_at(text, units)), [0, 1, 3, 7, 8, 8]);
        assert_eq!(units_in(&text[..7]), 4);
    }
}
