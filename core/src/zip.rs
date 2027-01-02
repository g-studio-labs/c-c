//! In-app `.zip` archive inspection, safe entry classification, and URL mapping.
//!
//! Mirrors `backend/internal/adapters/handler/zip_attachment.go` and
//! `app/src/lib/zip.ts` so every attachment surface (tasks, chat, DMs, docs,
//! doc pages, notes, and wall posts) derives the exact `/zip` and
//! `/zip/entry` endpoints and enforces identical sanitization and active-file
//! blocking rules.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::session::unwrap_data;
use crate::task::{attachment_path, image_type, Picture};
use crate::transport::Reply;
use crate::Core;

/// Maximum byte size fetched for inline text entry previews (matches backend `maxZipTextPreviewBytes`).
pub const ZIP_TEXT_PREVIEW_LIMIT_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum ZipEntryKind {
    Image,
    Pdf,
    Text,
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ZipEntryInfo {
    pub index: u32,
    #[serde(default)]
    pub raw_path: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub uncompressed_bytes: u64,
    #[serde(default)]
    pub compressed_bytes: u64,
    pub kind: ZipEntryKind,
    #[serde(default)]
    pub active_blocked: bool,
    #[serde(default)]
    pub content_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ZipArchiveListing {
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub compressed_bytes: u64,
    #[serde(default)]
    pub uncompressed_bytes: u64,
    #[serde(default)]
    pub entry_count: u32,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub entries: Vec<ZipEntryInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ZipEntryClassification {
    pub kind: ZipEntryKind,
    pub active_blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ZipTextPreview {
    pub text: String,
    pub truncated: bool,
}

fn url_origin(url: &str) -> Option<(String, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    if host.is_empty() {
        return None;
    }
    Some((format!("{scheme}://{}", host.to_ascii_lowercase()), &rest[end..]))
}

/// Normalizes a relative or same-origin attachment URL to its server path,
/// stripping `#fragment` and any `?token=` query parameter so credentials never
/// propagate. Returns `None` for external origins or non-attachment paths.
pub fn attachment_url_path(url: &str, base_url: &str) -> Option<String> {
    if url.chars().any(|c| c.is_control()) {
        return None;
    }
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let relative = if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        trimmed.to_string()
    } else {
        let (from, rest) = url_origin(trimmed)?;
        let (ours, _) = url_origin(base_url.trim())?;
        if from != ours {
            return None;
        }
        if rest.is_empty() || !rest.starts_with('/') {
            format!("/{rest}")
        } else {
            rest.to_string()
        }
    };

    let without_fragment = relative.split('#').next().unwrap_or(&relative);
    let (raw_path, query) = without_fragment.split_once('?').unwrap_or((without_fragment, ""));
    if query.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let clean_path = attachment_path(raw_path)?;
    if !clean_path.contains("/attachments/") {
        return None;
    }

    let kept_params: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            if pair.is_empty() {
                return false;
            }
            let key = pair.split_once('=').map_or(*pair, |(k, _)| k);
            !key.eq_ignore_ascii_case("token")
        })
        .collect();
    if kept_params.is_empty() {
        Some(clean_path.to_string())
    } else {
        Some(format!("{clean_path}?{}", kept_params.join("&")))
    }
}

/// Maps any `/raw` attachment URL across task, chat, DM, doc, doc-page, note,
/// or wall post to its `/zip` inspection listing endpoint.
pub fn zip_listing_path(url: &str, base_url: &str) -> Option<String> {
    let path = attachment_url_path(url, base_url)?;
    let (clean_path, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
    let stem = clean_path.strip_suffix("/raw")?;
    let next = format!("{stem}/zip");
    if query.is_empty() {
        Some(next)
    } else {
        Some(format!("{next}?{query}"))
    }
}

/// Maps any `/raw` attachment URL to its `/zip/entry?index=...` endpoint.
pub fn zip_entry_path(
    url: &str,
    base_url: &str,
    index: u32,
    download: bool,
    preview: bool,
) -> Option<String> {
    let path = attachment_url_path(url, base_url)?;
    let (clean_path, _) = path.split_once('?').unwrap_or((path.as_str(), ""));
    let stem = clean_path.strip_suffix("/raw")?;
    let mut out = format!("{stem}/zip/entry?index={index}");
    if download {
        out.push_str("&download=1");
    }
    if preview {
        out.push_str("&preview=1");
    }
    Some(out)
}

/// Returns true if `file_name` ends with `.zip` (case-insensitive).
pub fn is_zip_file(file_name: &str) -> bool {
    file_name
        .trim()
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip"))
}

/// Returns true if `url` points to a server attachment and either `label` or
/// the attachment path ends with `.zip`.
pub fn is_zip_attachment(url: Option<&str>, label: &str, base_url: &str) -> bool {
    let Some(url) = url else { return false };
    let Some(path) = attachment_url_path(url, base_url) else {
        return false;
    };
    let clean_path = path.split('?').next().unwrap_or(&path);
    is_zip_file(label) || is_zip_file(clean_path)
}

/// Finds the link label for `url` inside `markdown` (`[label](target)`),
/// comparing both exact targets and normalized server attachment paths.
pub fn markdown_link_label(markdown: &str, url: &str, base_url: &str) -> Option<String> {
    let target_norm = attachment_url_path(url, base_url);
    let chars: Vec<char> = markdown.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            let mut j = i + 1;
            let mut label = String::new();
            let mut found_close = false;
            while j < chars.len() {
                if chars[j] == '\\' && j + 1 < chars.len() {
                    label.push(chars[j + 1]);
                    j += 2;
                    continue;
                }
                if chars[j] == ']' {
                    found_close = true;
                    break;
                }
                label.push(chars[j]);
                j += 1;
            }
            if found_close && chars.get(j + 1) == Some(&'(') {
                let mut k = j + 2;
                let mut dest = String::new();
                while k < chars.len() && chars[k] != ')' {
                    dest.push(chars[k]);
                    k += 1;
                }
                if k < chars.len() && chars[k] == ')' {
                    let href = dest.split_whitespace().next().unwrap_or("");
                    let matches = href == url.trim()
                        || target_norm
                            .as_ref()
                            .is_some_and(|norm| attachment_url_path(href, base_url).as_ref() == Some(norm));
                    if matches {
                        let cleaned = label.trim();
                        if !cleaned.is_empty() {
                            return Some(cleaned.to_string());
                        }
                    }
                    i = k + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    None
}

// Shared normalization trims outer whitespace/control/trailing dots first so
// `"evil.svg\t"` stays `.svg`, then replaces internal control and Win32-illegal chars.
fn normalize_zip_entry_name(raw_name: &str) -> String {
    let base = match raw_name.rfind(['/', '\\']) {
        Some(idx) => &raw_name[idx + 1..],
        None => raw_name,
    };
    let trimmed_edges = base
        .trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace() || c.is_control());
    let replaced: String = trimmed_edges
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    replaced
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string()
}

fn is_win32_reserved_stem(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    matches!(
        stem.to_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "COM¹"
            | "COM²"
            | "COM³"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
            | "LPT¹"
            | "LPT²"
            | "LPT³"
    )
}

/// Sanitizes an entry or archive filename before writing to disk: strips all
/// path components, leading dots/whitespace, Win32-illegal/control characters,
/// and neutralizes reserved Win32 device stems (`CON`, `NUL`, `COM1`..`LPT³`).
pub fn safe_zip_download_name(raw_name: &str) -> String {
    let normalized = normalize_zip_entry_name(raw_name);
    let trimmed = normalized
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() {
        "file".to_string()
    } else if is_win32_reserved_stem(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn entry_extension(normalized_name: &str) -> String {
    normalized_name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_active_source_ext(ext: &str) -> bool {
    matches!(
        ext,
        "html" | "htm" | "svg" | "mjs" | "cjs" | "js" | "jsx" | "xhtml" | "xml" | "xsl" | "xslt"
    )
}

fn is_raster_image_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "gif")
}

fn is_plain_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "md" | "markdown"
            | "txt"
            | "csv"
            | "tsv"
            | "json"
            | "log"
            | "yml"
            | "yaml"
            | "toml"
            | "ini"
            | "conf"
            | "env"
            | "css"
            | "sql"
            | "go"
            | "ts"
            | "tsx"
            | "py"
            | "rs"
            | "sh"
            | "rb"
            | "java"
            | "c"
            | "cpp"
            | "h"
    )
}

/// Client-side defense in depth: active files (`.html`, `.svg`, `.js`, `.xml`)
/// are always classified as plain text with `active_blocked: true` and are
/// never rendered as images or documents even if server metadata says otherwise.
pub fn classify_zip_entry(entry: &ZipEntryInfo) -> ZipEntryClassification {
    let raw = if entry.name.trim().is_empty() {
        entry.raw_path.as_str()
    } else {
        entry.name.as_str()
    };
    let normalized = normalize_zip_entry_name(raw);
    let ext = entry_extension(&normalized);

    if is_active_source_ext(&ext) {
        return ZipEntryClassification {
            kind: ZipEntryKind::Text,
            active_blocked: true,
        };
    }
    if entry.kind == ZipEntryKind::Image && is_raster_image_ext(&ext) {
        return ZipEntryClassification {
            kind: ZipEntryKind::Image,
            active_blocked: false,
        };
    }
    if entry.kind == ZipEntryKind::Pdf && ext == "pdf" {
        return ZipEntryClassification {
            kind: ZipEntryKind::Pdf,
            active_blocked: false,
        };
    }
    if entry.kind == ZipEntryKind::Text || is_plain_text_ext(&ext) {
        return ZipEntryClassification {
            kind: ZipEntryKind::Text,
            active_blocked: entry.active_blocked,
        };
    }
    ZipEntryClassification {
        kind: ZipEntryKind::Binary,
        active_blocked: false,
    }
}

/// Filters archive entries by case-insensitive substring match against literal
/// path, name, and folder.
pub fn filter_zip_entries<'a>(entries: &'a [ZipEntryInfo], query: &str) -> Vec<&'a ZipEntryInfo> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| {
            entry.raw_path.to_ascii_lowercase().contains(&needle)
                || entry.name.to_ascii_lowercase().contains(&needle)
                || entry.folder.to_ascii_lowercase().contains(&needle)
        })
        .collect()
}

/// Formats byte counts compactly (`0 B`, `1.4 KB`, `12 KB`, `2.3 MB`).
pub fn format_zip_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = bytes as f64 / 1024.0;
    if bytes < 1024 * 1024 {
        if bytes < 10 * 1024 {
            return format!("{kb:.1} KB");
        }
        return format!("{kb:.0} KB");
    }
    let mb = bytes as f64 / (1024.0 * 1024.0);
    format!("{mb:.1} MB")
}

fn bounded_utf8_preview(bytes: &[u8]) -> String {
    let limit = bytes.len().min(ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize);
    let mut slice = &bytes[..limit];
    for _ in 0..3 {
        match std::str::from_utf8(slice) {
            Ok(valid) => return valid.to_string(),
            Err(err) if err.error_len().is_none() && !slice.is_empty() => {
                // Trim incomplete trailing UTF-8 sequence at the byte cap.
                slice = &slice[..slice.len() - 1];
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(slice).into_owned()
}

fn invalid_attachment_error() -> ApiError {
    ApiError::Server {
        status: 400,
        code: "not-an-attachment".to_string(),
        message: "That file does not live in this server".to_string(),
    }
}

impl Core {
    /// Fetches the typed `.zip` archive listing (`/zip`) for any attachment URL
    /// across tasks, chat, DMs, docs, doc pages, notes, and wall posts.
    pub async fn zip_listing(&self, attachment_url: &str) -> Result<ZipArchiveListing, ApiError> {
        let path = zip_listing_path(attachment_url, self.base_url()).ok_or_else(invalid_attachment_error)?;
        let bytes = self.download(&path).await?;
        let reply = Reply {
            status: 200,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        };
        unwrap_data(&reply)
    }

    /// Fetches a bounded plain-text preview (`/zip/entry?index=...&preview=1`)
    /// via chunked streaming without buffering multi-megabyte bodies into RAM.
    pub async fn zip_entry_text_preview(
        &self,
        attachment_url: &str,
        index: u32,
    ) -> Result<ZipTextPreview, ApiError> {
        let path = zip_entry_path(attachment_url, self.base_url(), index, false, true)
            .ok_or_else(invalid_attachment_error)?;
        let cap = ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize + 1;
        let bytes = self.download_bounded(&path, cap).await?;
        let truncated = bytes.len() > ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize;
        Ok(ZipTextPreview {
            text: bounded_utf8_preview(&bytes),
            truncated,
        })
    }

    /// Fetches and validates a raster image entry (`/zip/entry?index=...`)
    /// by checking actual magic bytes so disguised HTML/SVG polyglots are rejected.
    pub async fn zip_entry_picture(&self, attachment_url: &str, index: u32) -> Result<Picture, ApiError> {
        let path = zip_entry_path(attachment_url, self.base_url(), index, false, false)
            .ok_or_else(invalid_attachment_error)?;
        let bytes = self.download(&path).await?;
        let mime = image_type(&bytes).ok_or_else(|| ApiError::Server {
            status: 400,
            code: "not-an-image".to_string(),
            message: "That file is not an image".to_string(),
        })?;
        Ok(Picture {
            mime: mime.to_string(),
            bytes,
        })
    }

    /// Streams a single `.zip` entry (`/zip/entry?index=...&download=1`) to `target`.
    pub async fn save_zip_entry(
        &self,
        attachment_url: &str,
        index: u32,
        target: &std::path::Path,
    ) -> Result<(), ApiError> {
        let path = zip_entry_path(attachment_url, self.base_url(), index, true, false)
            .ok_or_else(invalid_attachment_error)?;
        self.download_to(&path, target).await
    }

    /// Streams any normalized server attachment `/raw` URL to `target`.
    pub async fn save_attachment_url(
        &self,
        attachment_url: &str,
        target: &std::path::Path,
    ) -> Result<(), ApiError> {
        let path = attachment_url_path(attachment_url, self.base_url()).ok_or_else(invalid_attachment_error)?;
        self.download_to(&path, target).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://cac.example.com";

    fn entry(index: u32, raw_path: &str, name: &str, kind: ZipEntryKind) -> ZipEntryInfo {
        ZipEntryInfo {
            index,
            raw_path: raw_path.to_string(),
            folder: raw_path
                .rsplit_once('/')
                .map(|(f, _)| f.to_string())
                .unwrap_or_default(),
            name: name.to_string(),
            uncompressed_bytes: 1024,
            compressed_bytes: 512,
            kind,
            active_blocked: false,
            content_type: String::new(),
        }
    }

    #[test]
    fn derives_zip_listing_and_entry_urls_across_all_surfaces() {
        let surfaces = [
            "/api/v1/tasks/t1/attachments/a1/raw",
            "/api/v1/task-spaces/sp1/chat/attachments/a2/raw",
            "/api/v1/dm/dm1/attachments/a3/raw",
            "/api/v1/docs/doc1/attachments/a4/raw",
            "/api/v1/notes/note1/attachments/a5/raw",
            "/api/v1/posts/attachments/a6/raw",
        ];
        for raw in surfaces {
            let expected_zip = format!("{}/zip", raw.strip_suffix("/raw").unwrap());
            let expected_entry = format!("{}/zip/entry?index=3", raw.strip_suffix("/raw").unwrap());
            assert_eq!(zip_listing_path(raw, BASE).as_deref(), Some(expected_zip.as_str()));
            assert_eq!(
                zip_entry_path(raw, BASE, 3, false, false).as_deref(),
                Some(expected_entry.as_str())
            );
            assert_eq!(
                zip_entry_path(&format!("{BASE}{raw}?token=secret"), BASE, 3, true, false).as_deref(),
                Some(format!("{expected_entry}&download=1").as_str())
            );
            assert_eq!(
                attachment_url_path(&format!("{BASE}{raw}?TOKEN=secret&view=1"), BASE).as_deref(),
                Some(format!("{raw}?view=1").as_str())
            );
            assert_eq!(
                zip_entry_path(raw, BASE, 3, false, true).as_deref(),
                Some(format!("{expected_entry}&preview=1").as_str())
            );
        }

        // Cross-origin, traversal, control/whitespace queries, and non-attachment URLs must be rejected.
        for bad in [
            "https://evil.example.com/api/v1/tasks/t1/attachments/a1/raw",
            "https://cac.example.com.evil.com/api/v1/tasks/t1/attachments/a1/raw",
            "/api/v1/tasks/../auth/me/raw",
            "//other.example/api/v1/posts/attachments/a1/raw",
            "/api/v1/tasks/t1/attachments/a1",
            "/api/v1/auth/me",
            "/api/v1/tasks/t1/attachments/a1/raw?foo=bar baz",
            "/api/v1/tasks/t1/attachments/a1/raw?foo=bar\r\n",
            "/api/v1/tasks/t1/attachments/a1/raw?foo=bar\r\nbaz=1",
        ] {
            assert_eq!(zip_listing_path(bad, BASE), None, "unexpected listing path for {bad}");
            assert_eq!(zip_entry_path(bad, BASE, 0, false, false), None, "unexpected entry path for {bad}");
        }
    }

    #[test]
    fn detects_zip_attachments_and_markdown_labels() {
        assert!(is_zip_file("bundle.zip"));
        assert!(is_zip_file("  ARCHIVE.ZIP "));
        assert!(!is_zip_file("archive.tar.gz"));
        assert!(!is_zip_file("zip"));

        assert!(is_zip_attachment(
            Some("/api/v1/dm/c1/attachments/a1/raw"),
            "shots.zip",
            BASE
        ));
        assert!(is_zip_attachment(
            Some("https://cac.example.com/api/v1/posts/attachments/p1/raw?token=t"),
            "release.ZIP",
            BASE
        ));
        assert!(!is_zip_attachment(
            Some("https://evil.example.com/api/v1/dm/c1/attachments/a1/raw"),
            "shots.zip",
            BASE
        ));
        assert!(!is_zip_attachment(
            Some("/api/v1/dm/c1/attachments/a1/raw"),
            "report.pdf",
            BASE
        ));

        let md = "See [release \\[1\\].zip](/api/v1/posts/attachments/p1/raw) and [notes.txt](/api/v1/posts/attachments/p2/raw).";
        assert_eq!(
            markdown_link_label(md, "https://cac.example.com/api/v1/posts/attachments/p1/raw?token=abc", BASE).as_deref(),
            Some("release [1].zip")
        );
        assert_eq!(
            markdown_link_label(md, "/api/v1/posts/attachments/p2/raw", BASE).as_deref(),
            Some("notes.txt")
        );
    }

    #[test]
    fn sanitizes_download_filenames_against_traversal_and_control_chars() {
        assert_eq!(safe_zip_download_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_zip_download_name(r"..\..\Windows\System32\calc.exe"), "calc.exe");
        assert_eq!(safe_zip_download_name("...hidden.txt"), "hidden.txt");
        assert_eq!(safe_zip_download_name(". .dotfile"), "dotfile");
        assert_eq!(safe_zip_download_name("evil\"name\r\n\0.txt"), "evil_name___.txt");
        assert_eq!(safe_zip_download_name("evil.SVG.\u{00a0}"), "evil.SVG");
        assert_eq!(safe_zip_download_name("   ...  "), "file");
        assert_eq!(safe_zip_download_name(""), "file");

        // Win32 drive prefixes, NTFS alternate data streams, illegal chars, and reserved device stems.
        let win_drive = safe_zip_download_name("C:evil.exe");
        assert!(!win_drive.contains(':'), "drive prefix colon leaked: {win_drive}");
        assert_eq!(win_drive, "C_evil.exe");
        let ads = safe_zip_download_name("note.txt:evil.dll");
        assert!(!ads.contains(':'), "NTFS ADS colon leaked: {ads}");
        assert_eq!(ads, "note.txt_evil.dll");
        assert_eq!(safe_zip_download_name("a<b>c|d?e*f.txt"), "a_b_c_d_e_f.txt");
        assert_eq!(safe_zip_download_name("CON"), "_CON");
        assert_eq!(safe_zip_download_name("NUL.txt"), "_NUL.txt");
        assert_eq!(safe_zip_download_name("AUX.zip"), "_AUX.zip");
        assert_eq!(safe_zip_download_name("com1.html"), "_com1.html");
        assert_eq!(safe_zip_download_name("lpt9.log"), "_lpt9.log");
        assert_eq!(safe_zip_download_name("COM².txt"), "_COM².txt");
        assert_eq!(safe_zip_download_name("LPT³.bin"), "_LPT³.bin");
    }

    #[test]
    fn blocks_active_content_from_ever_classifying_as_image_or_pdf() {
        for tricky in [
            entry(0, "x/payload.html", "payload.html", ZipEntryKind::Image),
            entry(1, "x/icon.svg", "icon.svg", ZipEntryKind::Image),
            entry(2, "x/evil.html ", "evil.html ", ZipEntryKind::Binary),
            entry(3, "x/evil.svg\t", "evil.svg\t", ZipEntryKind::Image),
            entry(4, "x/evil.SVG.\u{00a0}", "evil.SVG.\u{00a0}", ZipEntryKind::Image),
            entry(5, "x/script.js", "script.js", ZipEntryKind::Text),
            entry(6, "x/doc.xhtml", "doc.xhtml", ZipEntryKind::Pdf),
            entry(7, "x/com1.html", "com1.html", ZipEntryKind::Binary),
        ] {
            let classified = classify_zip_entry(&tricky);
            assert_eq!(classified.kind, ZipEntryKind::Text, "must force plain text for {}", tricky.name);
            assert!(classified.active_blocked, "must flag active_blocked for {}", tricky.name);
        }

        // Control chars/quotes replaced with '_' break extensions identically for classification and download,
        // never collapsing into .html on disk.
        for obfuscated in [
            entry(6, "x/evil.ht\0ml", "evil.ht\0ml", ZipEntryKind::Binary),
            entry(7, "x/evil.html\"", "evil.html\"", ZipEntryKind::Binary),
        ] {
            let classified = classify_zip_entry(&obfuscated);
            assert_eq!(classified.kind, ZipEntryKind::Binary);
            assert!(!classified.active_blocked);
            assert!(!safe_zip_download_name(&obfuscated.name).to_ascii_lowercase().ends_with(".html"));
        }

        let png = entry(7, "shots/01.png", "01.png", ZipEntryKind::Image);
        assert_eq!(
            classify_zip_entry(&png),
            ZipEntryClassification {
                kind: ZipEntryKind::Image,
                active_blocked: false
            }
        );

        let pdf = entry(8, "docs/spec.pdf", "spec.pdf", ZipEntryKind::Pdf);
        assert_eq!(
            classify_zip_entry(&pdf),
            ZipEntryClassification {
                kind: ZipEntryKind::Pdf,
                active_blocked: false
            }
        );

        let bin = entry(9, "bin/data.bin", "data.bin", ZipEntryKind::Binary);
        assert_eq!(
            classify_zip_entry(&bin),
            ZipEntryClassification {
                kind: ZipEntryKind::Binary,
                active_blocked: false
            }
        );
    }

    #[test]
    fn filters_entries_and_formats_sizes() {
        let entries = vec![
            entry(0, "shots/login.png", "login.png", ZipEntryKind::Image),
            entry(1, "docs/readme.md", "readme.md", ZipEntryKind::Text),
            entry(2, "../escape/secret.txt", "secret.txt", ZipEntryKind::Text),
        ];
        assert_eq!(filter_zip_entries(&entries, "").len(), 3);
        assert_eq!(filter_zip_entries(&entries, "SHOTS").len(), 1);
        assert_eq!(filter_zip_entries(&entries, "../escape")[0].index, 2);
        assert_eq!(format_zip_bytes(0), "0 B");
        assert_eq!(format_zip_bytes(512), "512 B");
        assert_eq!(format_zip_bytes(1536), "1.5 KB");
        assert_eq!(format_zip_bytes(12 * 1024), "12 KB");
        assert_eq!(format_zip_bytes(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn bounded_utf8_preview_trims_incomplete_multibyte_tail_at_limit() {
        let mut buf = vec![b'a'; ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize - 1];
        // Put a 2-byte UTF-8 sequence starting at the last byte of the cap.
        buf.extend_from_slice("é".as_bytes());
        let preview = bounded_utf8_preview(&buf);
        assert_eq!(preview.len(), ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize - 1);
    }
}
