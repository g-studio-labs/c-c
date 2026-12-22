//! The open task, for a phone. One is open at a time: opening another drops
//! the previous one.

use cac_core::{AppLink, Choice, CommentDraft, Destinations, Locale, MentionEdit, MentionPerson, TaskDraft, TaskSheet};

use crate::{CacCore, CacError};

/// What the task screen paints, read at once.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TaskView {
    /// The visit it belongs to (`Workspace.visit`): one of another is not to
    /// be painted.
    pub visit: u64,
    /// The task that is open, even before it has arrived. `None`: none, or it
    /// was deleted.
    pub task_id: Option<String>,
    pub sheet: Option<TaskSheet>,
    /// Catalog key that says why there is no sheet yet.
    pub waiting: Option<String>,
    pub loading: bool,
    /// Who the task can be given to, with who has it.
    pub assignees: Vec<Choice>,
}

/// A position in a `String` of Kotlin or Swift (UTF-16) as the core counts it
/// (UTF-8 bytes), and back. One that falls inside a character goes to its start.
fn to_bytes(text: &str, utf16: u32) -> usize {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16() as u32;
        if units > utf16 {
            return at;
        }
    }
    text.len()
}

fn to_utf16(text: &str, bytes: usize) -> u32 {
    text.char_indices().take_while(|(at, _)| *at < bytes).map(|(_, c)| c.len_utf16() as u32).sum()
}

/// Whether to warn that a public comment will reach nobody.
#[uniffi::export]
pub fn comment_reaches_no_one(client_reads: bool, no_reporter: bool, internal: bool) -> bool {
    cac_core::reaches_no_one(client_reads, no_reporter, internal)
}

/// Above this the core refuses a file: no need to read more of it.
#[uniffi::export]
pub fn max_attachment_bytes() -> u64 {
    cac_core::MAX_ATTACHMENT_BYTES as u64
}

#[uniffi::export]
impl CacCore {
    pub fn task_view(&self, locale: Locale) -> TaskView {
        let (visit, view) = self.within(|core| {
            core.at_once(|core| {
                let tasks = core.tasks();
                let state = tasks.state();
                let mut sheet = tasks.sheet(locale);
                if let (Some(sheet), Some(detail)) = (sheet.as_mut(), state.detail.as_ref()) {
                    sheet.shorten_dates(detail, locale, chrono::Local::now().naive_local());
                }
                TaskView {
                    visit: 0,
                    task_id: state.task_id.clone(),
                    sheet,
                    waiting: state.waiting_reason().map(Into::into),
                    loading: state.loading,
                    assignees: tasks.assignee_choices(),
                }
            })
        });
        TaskView { visit, ..view }
    }

    /// Opens a task by its id or by the ref people write (`proteus-12`), and
    /// answers its id. `None`: the server says there is none by that name. An
    /// error: the ref could not be asked about, which is worth a retry. A
    /// failure to load the task itself shows in `task_view`.
    pub async fn open_task(&self, written: String) -> Result<Option<String>, CacError> {
        self.run(move |core| async move {
            let tasks = core.tasks();
            Ok(tasks.open_written(&written).await?.then(|| tasks.state().task_id).flatten())
        })
        .await
    }

    pub fn close_task(&self) {
        self.within(|core| core.tasks().close())
    }

    /// Asks for it again without emptying it.
    pub async fn refresh_task(&self) {
        self.run(|core| async move { core.tasks().refresh().await }).await
    }

    // Changes

    pub async fn set_task_status(&self, status_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().set_status(&status_id).await?) }).await
    }

    /// Why moving to `status_id` failed, said.
    pub fn task_status_error(&self, locale: Locale, error: CacError, status_id: String) -> String {
        self.within(|core| core.tasks().status_error_phrase(locale, &error.into_core(), &status_id, "errors:fallback.generic"))
    }

    pub async fn set_task_priority(&self, priority: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().set_priority(&priority).await?) }).await
    }

    /// `YYYY-MM-DD`, a day and not an instant; `None` removes it.
    pub async fn set_task_due(&self, day: Option<String>) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().set_due(day.as_deref()).await?) }).await
    }

    pub async fn toggle_task_assignee(&self, user_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().toggle_assignee(&user_id).await?) }).await
    }

    /// Saves what someone edited from `base`, what the text said when they
    /// opened it. A value back means nothing was saved: someone else wrote that
    /// meanwhile. Calling again with it as `base` saves over it.
    pub async fn save_task_title(&self, base: String, title: String) -> Result<Option<String>, CacError> {
        self.run(move |core| async move { Ok(core.tasks().save_title(&base, &title).await?) }).await
    }

    pub async fn save_task_description(&self, base: String, description: String) -> Result<Option<String>, CacError> {
        self.run(move |core| async move { Ok(core.tasks().save_description(&base, &description).await?) }).await
    }

    pub async fn set_subtask_done(&self, subtask_id: String, done: bool) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().set_subtask_done(&subtask_id, done).await?) }).await
    }

    // A new task

    /// The lists a new task can go to, as what My work is looking at narrows it.
    pub fn task_destinations(&self) -> Destinations {
        self.within(|core| core.tasks().destinations())
    }

    pub async fn people_to_assign(&self) -> Vec<Choice> {
        self.run(move |core| async move { core.tasks().people_to_assign().await }).await
    }

    /// Creates it and answers its id. While one is on its way another is
    /// refused, so a second tap does not make two.
    pub async fn create_task(&self, draft: TaskDraft) -> Result<String, CacError> {
        self.run(move |core| async move { Ok(core.tasks().raise(draft).await?.id) }).await
    }

    // Comments

    /// Sends what was kept for the open task, with the visibility it was kept
    /// with, and forgets it. It goes on even if the screen is left.
    pub async fn send_comment_draft(&self, task_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.send_comment_draft(&task_id).await?) }).await
    }

    pub async fn edit_task_comment(&self, comment_id: String, body: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().edit_comment(&comment_id, &body).await?) }).await
    }

    pub async fn delete_task_comment(&self, comment_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().delete_comment(&comment_id).await?) }).await
    }

    /// Who to offer for the `@` before the cursor; `cursor` in UTF-16 units.
    pub fn task_mentions(&self, text: String, cursor: u32, internal: bool) -> Vec<MentionPerson> {
        self.within(|core| core.tasks().offered_mentions(&text, to_bytes(&text, cursor), internal))
    }

    /// The text with that person mentioned in place of the `@…`, and where the
    /// cursor ends up (UTF-16 units). `None`: there is no `@…` there any more.
    pub fn mention_in(&self, text: String, cursor: u32, person: MentionPerson) -> Option<MentionEdit> {
        let edit = cac_core::with_mention(&text, to_bytes(&text, cursor), &person)?;
        let cursor = to_utf16(&edit.text, edit.cursor as usize);
        Some(MentionEdit { cursor, ..edit })
    }

    /// The tasks where whoever is in has a comment that did not arrive.
    pub fn unsent_comments(&self) -> Vec<String> {
        self.within(|core| core.unsent_comments())
    }

    /// What whoever is in left written in that task and did not send.
    pub fn comment_draft(&self, task_id: String) -> Option<CommentDraft> {
        self.within(|core| core.comment_draft(&task_id))
    }

    /// `owner` is the `session.id` of who is writing, not of whoever is in when
    /// the call arrives.
    pub fn keep_comment_draft(&self, owner: String, task_id: String, text: String, internal: bool) {
        self.within(|core| core.keep_comment_draft(&owner, &task_id, &text, internal))
    }

    /// Where a link written in a text of the task leads: another screen, or
    /// the browser.
    pub fn link_target(&self, href: String) -> AppLink {
        self.within(|core| core.app_link(&href))
    }

    /// The address of the web for a link into cac that the phone has no screen
    /// for yet. `None`: it is not a link into cac.
    pub fn web_address(&self, href: String) -> Option<String> {
        self.within(|core| cac_core::app_route(&href, core.base_url()).map(|route| cac_core::web_url(&route, core.base_url())))
    }

    // Files

    /// The bytes of a file of the open task, by its id.
    pub async fn task_file(&self, attachment_id: String) -> Result<Vec<u8>, CacError> {
        self.run(move |core| async move { Ok(core.tasks().attachment_bytes(&attachment_id).await?) }).await
    }

    /// The id of the file of the open task a link in its text points to.
    pub fn linked_task_file(&self, href: String) -> Option<String> {
        self.within(|core| core.tasks().linked_attachment(&href).map(|file| file.id))
    }

    /// Uploads a file to the open task and cites it in its comment draft.
    pub async fn attach_to_comment(&self, task_id: String, file_name: String, bytes: Vec<u8>, internal: bool) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.attach_to_comment(&task_id, &file_name, bytes, internal).await?) }).await
    }

    pub async fn remove_task_file(&self, attachment_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.tasks().remove_attachment(&attachment_id).await?) }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breakages it catches: a mention put in the middle of a word because the
    /// phone counts UTF-16 units and the core bytes (accents, emoji), and a
    /// position inside a character that splits it.
    #[test]
    fn positions_go_from_the_phone_to_the_core_and_back() {
        let text = "año 🙂 @an";
        // a ñ o ␠ 🙂(2 units) ␠ @ a n
        assert_eq!(to_bytes(text, 0), 0);
        assert_eq!(to_bytes(text, 2), 3);
        assert_eq!(to_bytes(text, 6), 9);
        assert_eq!(to_bytes(text, 5), 5);
        assert_eq!(to_bytes(text, 10), text.len());
        assert_eq!(to_bytes(text, 99), text.len());
        assert_eq!(to_utf16(text, 3), 2);
        assert_eq!(to_utf16(text, 9), 6);
        assert_eq!(to_utf16(text, text.len()), 10);
    }
}

/// A file name that cannot leave the folder it is written in. Whoever uploaded
/// the file chose it, so write nothing under it without this.
#[uniffi::export]
pub fn safe_file_name(name: String) -> String {
    cac_core::safe_file_name(&name)
}
