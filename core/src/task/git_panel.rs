//! El panel «Desarrollo» de una tarea: lo que GitHub enlazó, ya dicho.
//! Vino de `app/src/components/TaskGitPanel.tsx`.
//!
//! Sólo enseña: lo que llega de GitHub no mueve la tarea.

use super::{TaskGitLink, TaskGitLinks};
use crate::texts::{text, text_count, text_with, Locale};

/// Una PR, con su estado ya normalizado (`open`, `draft`, `merged`, `closed`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GitPrRow {
    pub number: String,
    pub title: String,
    /// «repo · @autor».
    pub detail: String,
    pub state: String,
    /// «abierta», «fusionada»…
    pub state_label: String,
    /// Cómo se enlazó, si no fue por el texto: para el tooltip.
    pub via: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GitBranchRow {
    pub name: String,
    pub repo: String,
    pub deleted: bool,
    pub deleted_label: String,
    pub via: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GitCommitRow {
    /// Los siete primeros del sha.
    pub short: String,
    /// La primera línea del mensaje: el resto es para el log.
    pub title: String,
    pub author: Option<String>,
    /// La release en la que salió: lo que hay que mirar para cerrar la tarea.
    pub released_in: Option<String>,
    pub released_label: Option<String>,
    pub via: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GitPanel {
    /// «2 ramas · 1 PR · 5 commits», sólo con lo que hay.
    pub summary: String,
    pub prs: Vec<GitPrRow>,
    pub branches: Vec<GitBranchRow>,
    pub commits: Vec<GitCommitRow>,
    /// Cuántos commits dice el resumen (la lista puede traer menos).
    pub commit_count: i64,
    /// «5 commits», para el rótulo que despliega la lista.
    pub commits_label: String,
}

/// Sólo se abre lo que es de GitHub: llegó por un webhook.
pub fn is_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
}

fn pr_state(state: &str) -> &'static str {
    match state {
        "draft" => "draft",
        "merged" => "merged",
        "closed" => "closed",
        _ => "open",
    }
}

fn via_label(locale: Locale, link: &TaskGitLink) -> Option<String> {
    match link.via.as_str() {
        "branch" => Some(text(locale, "work:task.git.viaBranch")),
        "manual" => Some(text(locale, "work:task.git.viaManual")),
        _ => None,
    }
}

fn openable(link: &TaskGitLink) -> Option<String> {
    is_github_url(&link.html_url).then(|| link.html_url.clone())
}

/// `None` sin nada enlazado: entonces la pantalla pinta la línea «Enlazar una PR».
pub fn git_panel(git: Option<&TaskGitLinks>, locale: Locale) -> Option<GitPanel> {
    let git = git?;
    if git.prs.is_empty() && git.branches.is_empty() && git.commits.is_empty() {
        return None;
    }
    let commit_count = git.summary.commits;
    let mut parts = Vec::new();
    if !git.branches.is_empty() {
        parts.push(text_count(locale, "work:task.git.branches", git.branches.len() as i64));
    }
    if !git.prs.is_empty() {
        parts.push(text_count(locale, "work:task.git.prs", git.prs.len() as i64));
    }
    if commit_count > 0 {
        parts.push(text_count(locale, "work:task.git.commits", commit_count));
    }
    Some(GitPanel {
        summary: parts.join(" · "),
        prs: git
            .prs
            .iter()
            .map(|pr| {
                let state = pr_state(&pr.state);
                let author = if pr.author_login.is_empty() { String::new() } else { format!(" · @{}", pr.author_login) };
                GitPrRow {
                    number: pr.key.clone(),
                    title: pr.title.clone(),
                    detail: format!("{}{author}", pr.repo_full_name),
                    state: state.to_string(),
                    state_label: text(locale, &format!("work:task.git.state.{state}")),
                    via: via_label(locale, pr),
                    url: openable(pr),
                }
            })
            .collect(),
        branches: git
            .branches
            .iter()
            .map(|branch| GitBranchRow {
                name: branch.key.clone(),
                repo: branch.repo_full_name.clone(),
                deleted: branch.state == "deleted",
                deleted_label: text(locale, "work:task.git.deleted"),
                via: via_label(locale, branch),
            })
            .collect(),
        commits: git
            .commits
            .iter()
            .map(|commit| GitCommitRow {
                short: commit.key.chars().take(7).collect(),
                title: commit.title.lines().next().unwrap_or_default().to_string(),
                author: (!commit.author_login.is_empty()).then(|| format!("@{}", commit.author_login)),
                released_in: commit.released_in.as_ref().map(|release| release.tag.clone()),
                released_label: commit
                    .released_in
                    .as_ref()
                    .map(|release| text_with(locale, "work:task.git.releasedIn", &[("tag", &release.tag)])),
                via: via_label(locale, commit),
                url: openable(commit),
            })
            .collect(),
        commit_count,
        commits_label: text_count(locale, "work:task.git.commits", commit_count),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn links(value: serde_json::Value) -> TaskGitLinks {
        serde_json::from_value(value).unwrap()
    }

    fn pr(state: &str, url: &str, via: &str) -> serde_json::Value {
        json!({ "id": "p", "kind": "pr", "key": "12", "title": "Fix it", "repoFullName": "org/repo",
                "authorLogin": "ana", "state": state, "htmlUrl": url, "via": via })
    }

    #[test]
    fn nothing_linked_has_no_panel() {
        assert!(git_panel(None, Locale::Es).is_none());
        assert!(git_panel(Some(&links(json!({}))), Locale::Es).is_none());
    }

    /// Rotura que atrapa: abrir una dirección que no es de GitHub, o un
    /// estado desconocido que no caiga en «abierta».
    #[test]
    fn only_github_urls_open_and_unknown_states_read_as_open() {
        let git = links(json!({ "prs": [pr("weird", "https://evil.example/x", ""), pr("merged", "https://github.com/org/repo/pull/12", "branch")] }));
        let panel = git_panel(Some(&git), Locale::Es).unwrap();
        assert_eq!(panel.prs[0].state, "open");
        assert_eq!(panel.prs[0].url, None);
        assert_eq!(panel.prs[1].state, "merged");
        assert_eq!(panel.prs[1].state_label, "fusionada");
        assert_eq!(panel.prs[1].url.as_deref(), Some("https://github.com/org/repo/pull/12"));
        assert!(panel.prs[1].via.is_some());
        assert_eq!(panel.prs[0].detail, "org/repo · @ana");
    }

    /// Rotura que atrapa: enseñar el mensaje entero del commit, el sha entero,
    /// o contar los commits por la lista y no por el resumen.
    #[test]
    fn a_commit_shows_seven_characters_and_its_first_line_and_the_summary_counts() {
        let git = links(json!({
            "summary": { "commits": 40 },
            "branches": [{ "id": "b", "kind": "branch", "key": "feat/x", "repoFullName": "org/repo", "state": "deleted" }],
            "commits": [{ "id": "c", "kind": "commit", "key": "0123456789abcdef", "title": "first\nsecond",
                          "releasedIn": { "tag": "v1.2.3" } }],
        }));
        let panel = git_panel(Some(&git), Locale::Es).unwrap();
        assert_eq!(panel.commits[0].short, "0123456");
        assert_eq!(panel.commits[0].title, "first");
        assert_eq!(panel.commits[0].released_in.as_deref(), Some("v1.2.3"));
        assert_eq!(panel.summary, "1 rama · 40 commits");
        assert!(panel.branches[0].deleted);
    }
}
