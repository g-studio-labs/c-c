//! In-app `.zip` archive inspector and image gallery for native GPUI.
//!
//! Renders a modal over the window when any `.zip` attachment is clicked across
//! tasks, chat, DMs, wall posts, notes, docs, or channel media tabs. Supports
//! archive entry listing with search filtering, bounded-concurrency thumbnail
//! grids and full image stepping for 90+ images, safe plain-text previews (with
//! active HTML/SVG/JS/XML blocking), PDF handoff, and sanitized single-entry or
//! full-archive downloads.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use cac_core::{
    classify_zip_entry, error_phrase, filter_zip_entries, format_zip_bytes, picture_step,
    safe_zip_download_name, text_count, text_with, Picture, ZipArchiveListing,
    ZipEntryInfo, ZipEntryKind, ZIP_TEXT_PREVIEW_LIMIT_BYTES,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::files;
use crate::lang::{locale, tr};
use crate::pdf_preview::{Closed as PdfClosed, PdfPreview};
use crate::theme::Leading as _;

const MAX_CONCURRENT_THUMBS: usize = 4;
const MAX_CACHED_IMAGES: usize = 24;
const GALLERY_PAGE_SIZE: usize = 24;

/// Event emitted when the user closes the zip inspector modal.
pub(crate) struct ZipClosed;

impl EventEmitter<ZipClosed> for ZipViewer {}

struct ZipHost(Rc<dyn Fn(String, String, &mut Window, &mut App)>);

impl Global for ZipHost {}

/// Registers the window-level handler that opens the `.zip` inspector modal.
pub(crate) fn on_open_zip(cx: &mut App, open: impl Fn(String, String, &mut Window, &mut App) + 'static) {
    cx.set_global(ZipHost(Rc::new(open)));
}

/// Opens the `.zip` inspector in the window host if present. Returns `false`
/// when a screen is mounted standalone without a `Workspace` host.
pub(crate) fn open_zip(url: String, file_name: String, window: &mut Window, cx: &mut App) -> bool {
    let Some(host) = cx.try_global::<ZipHost>().map(|h| h.0.clone()) else {
        return false;
    };
    host(url, file_name, window, cx);
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewerTab {
    Files,
    Gallery,
}

#[derive(Clone)]
enum GalleryThumb {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

fn decode_picture(picture: Picture, svg: SvgRenderer) -> Option<Arc<RenderImage>> {
    let format = ImageFormat::from_mime_type(&picture.mime)?;
    Image::from_bytes(format, picture.bytes).to_image_data(svg).ok()
}

pub(crate) struct ZipViewer {
    url: String,
    file_name: String,
    focus: FocusHandle,
    before_focus: Option<FocusHandle>,
    focused: bool,
    loading: bool,
    error: Option<String>,
    listing: Option<ZipArchiveListing>,
    tab: ViewerTab,
    search_input: Entity<InputState>,
    search_query: String,
    _search_sub: Subscription,
    files_scroll: ScrollHandle,
    gallery_scroll: ScrollHandle,
    gallery_page: usize,
    gallery_preview: Option<usize>,
    thumbs: HashMap<u32, GalleryThumb>,
    thumb_lru: VecDeque<u32>,
    thumb_queue: VecDeque<u32>,
    queued_indices: HashSet<u32>,
    in_flight_thumbs: usize,
    text_entry: Option<ZipEntryInfo>,
    text_body: String,
    text_truncated: bool,
    text_loading: bool,
    text_error: Option<String>,
    text_scroll: ScrollHandle,
    pdf_preview: Option<(Entity<PdfPreview>, Subscription)>,
    notice: Option<String>,
}

impl ZipViewer {
    pub(crate) fn new(
        url: String,
        file_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = tr(cx, "common:zip.searchPlaceholder");
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let search_sub = cx.subscribe_in(&search_input, window, |this, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_query = input.read(cx).value().to_string();
                cx.notify();
            }
        });
        let viewer = Self {
            url,
            file_name,
            focus: cx.focus_handle(),
            before_focus: None,
            focused: false,
            loading: true,
            error: None,
            listing: None,
            tab: ViewerTab::Files,
            search_input,
            search_query: String::new(),
            _search_sub: search_sub,
            files_scroll: ScrollHandle::new(),
            gallery_scroll: ScrollHandle::new(),
            gallery_page: 0,
            gallery_preview: None,
            thumbs: HashMap::new(),
            thumb_lru: VecDeque::new(),
            thumb_queue: VecDeque::new(),
            queued_indices: HashSet::new(),
            in_flight_thumbs: 0,
            text_entry: None,
            text_body: String::new(),
            text_truncated: false,
            text_loading: false,
            text_error: None,
            text_scroll: ScrollHandle::new(),
            pdf_preview: None,
            notice: None,
        };
        viewer.fetch_listing(window, cx);
        viewer
    }

    fn fetch_listing(&self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.clone();
        let answer = Backend::ask(cx, move |core| async move { core.zip_listing(&url).await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(listing) => {
                        if !listing.file_name.trim().is_empty() && this.file_name.trim().is_empty() {
                            this.file_name = listing.file_name.clone();
                        }
                        this.listing = Some(listing);
                        this.error = None;
                    }
                    Err(err) => {
                        this.error = Some(error_phrase(locale(cx), &err, None));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn entries(&self) -> &[ZipEntryInfo] {
        self.listing.as_ref().map_or(&[], |l| l.entries.as_slice())
    }

    fn images(&self) -> Vec<ZipEntryInfo> {
        self.entries()
            .iter()
            .filter(|e| classify_zip_entry(e).kind == ZipEntryKind::Image)
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn in_flight_thumb_count(&self) -> usize {
        self.in_flight_thumbs
    }

    #[cfg(test)]
    pub(crate) fn cached_thumb_count(&self) -> usize {
        self.thumbs
            .values()
            .filter(|t| matches!(t, GalleryThumb::Ready(_)))
            .count()
    }

    fn protected_image_indices(&self) -> HashSet<u32> {
        let mut keep = HashSet::new();
        let images = self.images();
        if let Some(at) = self.gallery_preview {
            for idx in [at.checked_sub(1), Some(at), Some(at + 1)].into_iter().flatten() {
                if let Some(entry) = images.get(idx) {
                    keep.insert(entry.index);
                }
            }
        }
        keep
    }

    fn touch_lru(&mut self, index: u32) {
        self.thumb_lru.retain(|&i| i != index);
        self.thumb_lru.push_back(index);
        let protected = self.protected_image_indices();
        while self
            .thumbs
            .values()
            .filter(|t| matches!(t, GalleryThumb::Ready(_)))
            .count()
            > MAX_CACHED_IMAGES
        {
            let Some(pos) = self.thumb_lru.iter().position(|id| !protected.contains(id)) else {
                break;
            };
            if let Some(evict) = self.thumb_lru.remove(pos) {
                self.thumbs.remove(&evict);
            } else {
                break;
            }
        }
    }

    fn queue_image(&mut self, index: u32, prioritize: bool) {
        if matches!(
            self.thumbs.get(&index),
            Some(GalleryThumb::Loading | GalleryThumb::Ready(_) | GalleryThumb::Failed)
        ) {
            if matches!(self.thumbs.get(&index), Some(GalleryThumb::Ready(_))) {
                self.touch_lru(index);
            }
            return;
        }
        if self.queued_indices.contains(&index) {
            if prioritize {
                self.thumb_queue.retain(|&i| i != index);
                self.thumb_queue.push_front(index);
            }
            return;
        }
        self.queued_indices.insert(index);
        if prioritize {
            self.thumb_queue.push_front(index);
        } else {
            self.thumb_queue.push_back(index);
        }
    }

    fn drain_thumb_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while self.in_flight_thumbs < MAX_CONCURRENT_THUMBS {
            let Some(index) = self.thumb_queue.pop_front() else {
                break;
            };
            self.queued_indices.remove(&index);
            if self.thumbs.contains_key(&index) {
                continue;
            }
            self.thumbs.insert(index, GalleryThumb::Loading);
            self.in_flight_thumbs += 1;

            let url = self.url.clone();
            let answer = Backend::ask(cx, move |core| async move {
                core.zip_entry_picture(&url, index).await
            });
            let svg = cx.svg_renderer();
            cx.spawn_in(window, async move |this, cx| {
                let decoded = match answer.await {
                    Ok(Ok(picture)) => {
                        cx.background_spawn(async move { decode_picture(picture, svg) }).await
                    }
                    _ => None,
                };
                this.update_in(cx, |this, window, cx| {
                    this.in_flight_thumbs = this.in_flight_thumbs.saturating_sub(1);
                    if let Some(image) = decoded {
                        this.thumbs.insert(index, GalleryThumb::Ready(image));
                        this.touch_lru(index);
                    } else {
                        this.thumbs.insert(index, GalleryThumb::Failed);
                    }
                    this.drain_thumb_queue(window, cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before_focus.take() {
            before.focus(window, cx);
        }
        cx.emit(ZipClosed);
    }

    fn say_notice(&mut self, message: String, cx: &mut Context<Self>) {
        self.notice = Some(message);
        cx.notify();
    }

    fn download_whole_zip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let url = self.url.clone();
        let safe_name = safe_zip_download_name(&self.file_name);
        let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
        let chosen = cx.prompt_for_new_path(&home, Some(&safe_name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(target))) = chosen.await else { return };
            let Ok(answer) = this.update(cx, |_, cx| {
                Backend::ask(cx, move |core| async move {
                    core.save_attachment_url(&url, &target).await
                })
            }) else {
                return;
            };
            if let Ok(Err(err)) = answer.await {
                this.update(cx, |this, cx| {
                    let msg = error_phrase(locale(cx), &err, Some("common:misc.errSave"));
                    this.say_notice(msg, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn download_entry(&mut self, entry: &ZipEntryInfo, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let url = self.url.clone();
        let index = entry.index;
        let raw_name = if entry.name.trim().is_empty() {
            entry.raw_path.as_str()
        } else {
            entry.name.as_str()
        };
        let safe_name = safe_zip_download_name(raw_name);
        let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
        let chosen = cx.prompt_for_new_path(&home, Some(&safe_name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(target))) = chosen.await else { return };
            let Ok(answer) = this.update(cx, |_, cx| {
                Backend::ask(cx, move |core| async move {
                    core.save_zip_entry(&url, index, &target).await
                })
            }) else {
                return;
            };
            if let Ok(Err(err)) = answer.await {
                this.update(cx, |this, cx| {
                    let msg = error_phrase(locale(cx), &err, Some("common:misc.errSave"));
                    this.say_notice(msg, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn open_entry(&mut self, entry: ZipEntryInfo, window: &mut Window, cx: &mut Context<Self>) {
        let classified = classify_zip_entry(&entry);
        match classified.kind {
            ZipEntryKind::Image => {
                let images = self.images();
                if let Some(pos) = images.iter().position(|img| img.index == entry.index) {
                    self.text_entry = None;
                    self.tab = ViewerTab::Gallery;
                    self.gallery_page = pos / GALLERY_PAGE_SIZE;
                    self.gallery_preview = Some(pos);
                    window.focus(&self.focus, cx);
                    self.prefetch_gallery_window(pos, window, cx);
                    cx.notify();
                }
            }
            ZipEntryKind::Text => {
                self.open_text_preview(entry, window, cx);
            }
            ZipEntryKind::Pdf => {
                self.open_pdf_entry(&entry, window, cx);
            }
            ZipEntryKind::Binary => {
                self.download_entry(&entry, window, cx);
            }
        }
    }

    fn open_text_preview(&mut self, entry: ZipEntryInfo, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.clone();
        let index = entry.index;
        self.text_entry = Some(entry);
        self.text_body.clear();
        self.text_truncated = false;
        self.text_error = None;
        self.text_loading = true;
        window.focus(&self.focus, cx);
        cx.notify();

        let answer = Backend::ask(cx, move |core| async move {
            core.zip_entry_text_preview(&url, index).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.text_loading = false;
                match result {
                    Ok(preview) => {
                        this.text_body = preview.text;
                        this.text_truncated = preview.truncated;
                    }
                    Err(err) => this.text_error = Some(error_phrase(locale(cx), &err, None)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_pdf_entry(&mut self, entry: &ZipEntryInfo, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let url = self.url.clone();
        let index = entry.index;
        let raw_name = if entry.name.trim().is_empty() {
            entry.raw_path.as_str()
        } else {
            entry.name.as_str()
        };
        let safe_name = safe_zip_download_name(raw_name);
        let answer = Backend::ask(cx, move |core| async move {
            files::fetch_for_opening(&std::env::temp_dir(), &safe_name, |target| async move {
                core.save_zip_entry(&url, index, &target).await
            })
            .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| match result {
                Ok(path) => {
                    let use_in_app = !cx.has_global::<files::Opener>();
                    if use_in_app && !crate::shell::show_pdf(&path, cx) {
                        let preview = cx.new(|cx| PdfPreview::new(&path, cx));
                        let sub = cx.subscribe(&preview, |this, _, _: &PdfClosed, cx| {
                            this.pdf_preview = None;
                            cx.notify();
                        });
                        this.pdf_preview = Some((preview, sub));
                        cx.notify();
                    } else {
                        files::open_document(&path, cx, |this, text, cx| this.say_notice(text, cx));
                    }
                }
                Err(Some(err)) => {
                    let msg = error_phrase(locale(cx), &err, Some("work:task.errOpenFile"));
                    this.say_notice(msg, cx);
                }
                Err(None) => {
                    this.say_notice(tr(cx, "work:task.errOpenFile"), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn prefetch_gallery_window(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let images = self.images();
        for idx in [Some(at), at.checked_sub(1), Some(at + 1)]
            .into_iter()
            .flatten()
        {
            if let Some(entry) = images.get(idx) {
                self.queue_image(entry.index, idx == at);
            }
        }
        self.drain_thumb_queue(window, cx);
    }

    fn step_gallery(&mut self, by: i32, window: &mut Window, cx: &mut Context<Self>) {
        let images = self.images();
        let Some(at) = self.gallery_preview else {
            return;
        };
        if let Some(to) = picture_step(images.len(), at, by) {
            self.gallery_preview = Some(to);
            self.gallery_page = to / GALLERY_PAGE_SIZE;
            self.prefetch_gallery_window(to, window, cx);
            cx.notify();
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pdf_preview.is_some() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if self.text_entry.is_some() {
                self.text_entry = None;
                cx.notify();
                return true;
            }
            if self.gallery_preview.is_some() {
                self.gallery_preview = None;
                cx.notify();
                return true;
            }
            self.close(window, cx);
            return true;
        }
        if self.tab == ViewerTab::Gallery && self.text_entry.is_none() && self.gallery_preview.is_some() {
            match key {
                "left" => {
                    self.step_gallery(-1, window, cx);
                    return true;
                }
                "right" => {
                    self.step_gallery(1, window, cx);
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn entry_icon(kind: ZipEntryKind, active_blocked: bool, cx: &App) -> Icon {
        let theme = cx.theme();
        if active_blocked {
            return Icon::new(Lucide::Code).size_4().text_color(theme.warning);
        }
        match kind {
            ZipEntryKind::Image => Icon::new(Lucide::Image).size_4().text_color(theme.primary),
            ZipEntryKind::Pdf => Icon::new(Lucide::FileText).size_4().text_color(theme.danger),
            ZipEntryKind::Text => Icon::new(Lucide::FileText).size_4().text_color(theme.muted_foreground),
            ZipEntryKind::Binary => Icon::new(Lucide::Archive).size_4().text_color(theme.muted_foreground),
        }
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, foreground, warning) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.warning,
        );
        let images_count = self.images().len();
        let summary = self.listing.as_ref().map(|listing| {
            let loc = locale(cx);
            let mut parts = vec![
                text_count(loc, "common:zip.filesCount", listing.entry_count as i64),
                format_zip_bytes(listing.uncompressed_bytes),
            ];
            if images_count > 0 {
                parts.push(text_count(loc, "common:zip.imagesCount", images_count as i64));
            }
            parts.join(" · ")
        });

        let has_listing = self.listing.is_some() && self.error.is_none();
        let tab_files_active = self.tab == ViewerTab::Files && self.text_entry.is_none();
        let tab_gallery_active = self.tab == ViewerTab::Gallery && self.text_entry.is_none();
        let gallery_label = text_with(
            locale(cx),
            "common:zip.tabGallery",
            &[("count", &images_count.to_string())],
        );

        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(border)
            .child(Icon::new(Lucide::Archive).size_4().flex_none().text_color(warning))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("zip-viewer-title")
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(foreground)
                            .aria_label(self.file_name.clone())
                            .child(self.file_name.clone())
                            .test_support(),
                    )
                    .when_some(summary, |this, line| {
                        this.child(
                            div()
                                .id("zip-viewer-summary")
                                .leading_xs()
                                .text_color(muted)
                                .aria_label(line.clone())
                                .child(line)
                                .test_support(),
                        )
                    }),
            )
            .when(has_listing, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded(px(8.))
                        .bg(theme.muted)
                        .p_0p5()
                        .child(
                            Button::new("zip-tab-files")
                                .small()
                                .map(|btn| {
                                    if tab_files_active {
                                        btn.secondary()
                                    } else {
                                        btn.ghost()
                                    }
                                })
                                .label(tr(cx, "common:zip.tabFiles"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.text_entry = None;
                                    this.tab = ViewerTab::Files;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("zip-tab-gallery")
                                .small()
                                .map(|btn| {
                                    if tab_gallery_active {
                                        btn.secondary()
                                    } else {
                                        btn.ghost()
                                    }
                                })
                                .disabled(images_count == 0)
                                .label(gallery_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.text_entry = None;
                                    this.tab = ViewerTab::Gallery;
                                    this.gallery_preview = None;
                                    this.queue_gallery_page(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                Button::new("zip-download-all")
                    .outline()
                    .small()
                    .icon(Icon::new(Lucide::Download))
                    .label(tr(cx, "common:zip.downloadZip"))
                    .on_click(cx.listener(|this, _, window, cx| this.download_whole_zip(window, cx))),
            )
            .child(
                Button::new("zip-viewer-close")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::X))
                    .tooltip(tr(cx, "common:zip.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
    }

    fn queue_gallery_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let images = self.images();
        let start = self.gallery_page * GALLERY_PAGE_SIZE;
        let end = (start + GALLERY_PAGE_SIZE).min(images.len());
        for entry in images.get(start..end).unwrap_or(&[]) {
            self.queue_image(entry.index, false);
        }
        self.drain_thumb_queue(window, cx);
    }

    fn render_files_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, foreground, chip_bg) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.muted,
        );
        let all_entries = self.entries();
        if all_entries.is_empty() {
            return div()
                .id("zip-files-empty")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_color(muted)
                .child(tr(cx, "common:zip.empty"))
                .test_support()
                .into_any_element();
        }

        let filtered: Vec<ZipEntryInfo> = filter_zip_entries(all_entries, &self.search_query)
            .into_iter()
            .cloned()
            .collect();
        let total = all_entries.len();
        let shown = filtered.len();
        let count_hint = (!self.search_query.trim().is_empty()).then(|| {
            text_with(
                locale(cx),
                "common:zip.matchingCount",
                &[
                    ("shown", &shown.to_string()),
                    ("total", &total.to_string()),
                ],
            )
        });

        let search_bar = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .id("zip-search-input")
                    .flex_1()
                    .min_w_0()
                    .child(
                        Input::new(&self.search_input)
                            .w_full()
                            .cleanable(true)
                            .prefix(Icon::new(Lucide::Search).size_4().text_color(muted)),
                    )
                    .test_support(),
            )
            .when_some(count_hint, |this, hint| {
                this.child(div().flex_none().leading_xs().text_color(muted).child(hint))
            });

        let table_header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(border)
            .bg(chip_bg.opacity(0.6))
            .leading_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(div().w(px(200.)).flex_none().child(tr(cx, "common:zip.folder")))
            .child(div().flex_1().min_w_0().child(tr(cx, "common:zip.name")))
            .child(div().w(px(84.)).flex_none().text_right().child(tr(cx, "common:zip.size")))
            .child(div().w(px(140.)).flex_none().text_right().child(tr(cx, "common:zip.actions")));

        let rows_body: AnyElement = if filtered.is_empty() {
            div()
                .id("zip-files-no-matches")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_color(muted)
                .child(tr(cx, "common:zip.noMatchingFiles"))
                .test_support()
                .into_any_element()
        } else {
            let root_label = tr(cx, "common:zip.rootFolder");
            let mono = theme.mono_font_family.clone();
            let rows: Vec<AnyElement> = filtered
                .into_iter()
                .map(|entry| {
                    let classified = classify_zip_entry(&entry);
                    let can_preview = classified.kind != ZipEntryKind::Binary;
                    let folder = if entry.folder.is_empty() {
                        root_label.clone()
                    } else {
                        entry.folder.clone()
                    };
                    let name = if entry.name.is_empty() {
                        entry.raw_path.clone()
                    } else {
                        entry.name.clone()
                    };
                    let open_entry_data = entry.clone();
                    let save_entry_data = entry.clone();
                    let idx = entry.index;
                    div()
                        .id(SharedString::from(format!("zip-entry-{idx}")))
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(border.opacity(0.6))
                        .hover(|s| s.bg(chip_bg.opacity(0.35)))
                        .leading_xs()
                        .child(
                            div()
                                .w(px(200.))
                                .flex_none()
                                .truncate()
                                .font_family(mono.clone())
                                .text_color(muted)
                                .child(folder),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Self::entry_icon(classified.kind, classified.active_blocked, cx))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(foreground)
                                        .child(name),
                                ),
                        )
                        .child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .text_right()
                                .text_color(muted)
                                .child(format_zip_bytes(entry.uncompressed_bytes)),
                        )
                        .child(
                            div()
                                .w(px(140.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .items_center()
                                .gap_1()
                                .when(can_preview, |this| {
                                    this.child(
                                        Button::new(SharedString::from(format!("zip-entry-preview-{idx}")))
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(Lucide::Eye))
                                            .label(tr(cx, "common:zip.preview"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_entry(open_entry_data.clone(), window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new(SharedString::from(format!("zip-entry-save-{idx}")))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(Lucide::Download))
                                        .tooltip(tr(cx, "common:zip.downloadFile"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.download_entry(&save_entry_data, window, cx);
                                        })),
                                ),
                        )
                        .test_support()
                        .into_any_element()
                })
                .collect();

            div()
                .id("zip-files-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.files_scroll)
                .children(rows)
                .test_support()
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(search_bar)
            .child(table_header)
            .child(rows_body)
            .into_any_element()
    }

    fn render_text_preview(&mut self, entry: ZipEntryInfo, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, foreground, chip_bg, warning, danger) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.muted,
            theme.warning,
            theme.danger,
        );
        let classified = classify_zip_entry(&entry);
        let truncated = entry.uncompressed_bytes > ZIP_TEXT_PREVIEW_LIMIT_BYTES || self.text_truncated;
        let save_entry = entry.clone();

        let toolbar = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(border)
            .bg(chip_bg.opacity(0.4))
            .leading_xs()
            .child(
                Button::new("zip-text-back")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::ArrowLeft))
                    .label(tr(cx, "common:zip.backToList"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.text_entry = None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(foreground)
                    .child(entry.raw_path.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(muted)
                    .child(format_zip_bytes(entry.uncompressed_bytes)),
            )
            .child(
                Button::new("zip-text-save")
                    .outline()
                    .small()
                    .icon(Icon::new(Lucide::Download))
                    .label(tr(cx, "common:zip.downloadFile"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.download_entry(&save_entry, window, cx);
                    })),
            );

        let body: AnyElement = if self.text_loading {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(Spinner::new().color(muted))
                .into_any_element()
        } else if let Some(err) = &self.text_error {
            div()
                .id("zip-text-error")
                .flex_1()
                .p_4()
                .text_color(danger)
                .child(err.clone())
                .test_support()
                .into_any_element()
        } else {
            div()
                .id("zip-text-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.text_scroll)
                .p_4()
                .child(
                    div()
                        .w_full()
                        .p_3()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(border)
                        .bg(chip_bg.opacity(0.35))
                        .font_family(theme.mono_font_family.clone())
                        .leading_xs()
                        .text_color(foreground)
                        .whitespace_normal()
                        .children(
                            self.text_body
                                .split('\n')
                                .map(|line| div().min_h(px(16.)).child(line.to_string())),
                        ),
                )
                .test_support()
                .into_any_element()
        };

        div()
            .id("zip-text-preview")
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(toolbar)
            .when(classified.active_blocked, |this| {
                this.child(
                    div()
                        .id("zip-text-active-notice")
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(warning.opacity(0.4))
                        .bg(warning.opacity(0.12))
                        .leading_xs()
                        .text_color(warning)
                        .child(Icon::new(Lucide::ShieldAlert).size_4().flex_none())
                        .child(tr(cx, "common:zip.activeBlockedNotice"))
                        .test_support(),
                )
            })
            .when(truncated, |this| {
                this.child(
                    div()
                        .id("zip-text-truncated-notice")
                        .flex_none()
                        .px_4()
                        .py_1p5()
                        .border_b_1()
                        .border_color(border)
                        .bg(chip_bg.opacity(0.5))
                        .leading_xs()
                        .text_color(muted)
                        .child(tr(cx, "common:zip.truncatedNotice"))
                        .test_support(),
                )
            })
            .child(body)
            .test_support()
            .into_any_element()
    }

    fn render_gallery_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let images = self.images();
        let (border, muted, foreground, chip_bg, primary, mono_font) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.muted_foreground,
                theme.foreground,
                theme.muted,
                theme.primary,
                theme.mono_font_family.clone(),
            )
        };
        if images.is_empty() {
            return div()
                .id("zip-gallery-empty")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_color(muted)
                .child(tr(cx, "common:zip.noImages"))
                .test_support()
                .into_any_element();
        }

        if let Some(at) = self.gallery_preview {
            let at = at.min(images.len().saturating_sub(1));
            self.gallery_preview = Some(at);
            self.prefetch_gallery_window(at, window, cx);
            let active = images[at].clone();
            let white = gpui_kit::white();
            let counter = text_with(
                locale(cx),
                "common:zip.imageCounter",
                &[
                    ("current", &(at + 1).to_string()),
                    ("total", &images.len().to_string()),
                ],
            );
            let has_prev = picture_step(images.len(), at, -1).is_some();
            let has_next = picture_step(images.len(), at, 1).is_some();

            let stage: AnyElement = match self.thumbs.get(&active.index) {
                Some(GalleryThumb::Ready(picture)) => img(picture.clone())
                    .id("zip-gallery-active-image")
                    .max_w_full()
                    .max_h_full()
                    .object_fit(ObjectFit::Contain)
                    .test_support()
                    .into_any_element(),
                Some(GalleryThumb::Failed) => div()
                    .id("zip-gallery-active-failed")
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_color(white.opacity(0.7))
                    .child(Icon::new(Lucide::Image).size_8())
                    .child(active.name.clone())
                    .test_support()
                    .into_any_element(),
                _ => div()
                    .id("zip-gallery-active-loading")
                    .child(Spinner::new().color(white))
                    .test_support()
                    .into_any_element(),
            };

            return div()
                .id("zip-gallery-stage")
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .bg(gpui_kit::black())
                .text_color(white)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(white.opacity(0.12))
                        .child(
                            Button::new("zip-gallery-back")
                                .ghost()
                                .small()
                                .icon(Icon::new(Lucide::ArrowLeft))
                                .label(tr(cx, "common:zip.backToGallery"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.gallery_preview = None;
                                    this.queue_gallery_page(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(div().flex_1()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .child(stage)
                        .child(
                            div().absolute().left_3().top_0().bottom_0().flex().items_center().child(
                                Button::new("zip-gallery-prev")
                                    .ghost()
                                    .large()
                                    .disabled(!has_prev)
                                    .icon(Icon::new(Lucide::ChevronLeft).size_6())
                                    .tooltip(tr(cx, "common:zip.previousImage"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.step_gallery(-1, window, cx);
                                    })),
                            ),
                        )
                        .child(
                            div().absolute().right_3().top_0().bottom_0().flex().items_center().child(
                                Button::new("zip-gallery-next")
                                    .ghost()
                                    .large()
                                    .disabled(!has_next)
                                    .icon(Icon::new(Lucide::ChevronRight).size_6())
                                    .tooltip(tr(cx, "common:zip.nextImage"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.step_gallery(1, window, cx);
                                    })),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .border_t_1()
                        .border_color(white.opacity(0.12))
                        .leading_xs()
                        .child(
                            div()
                                .id("zip-gallery-counter")
                                .font_weight(FontWeight::MEDIUM)
                                .aria_label(counter.clone())
                                .child(counter)
                                .test_support(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(mono_font)
                                .text_color(white.opacity(0.8))
                                .child(active.raw_path.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(white.opacity(0.65))
                                .child(format_zip_bytes(active.uncompressed_bytes)),
                        )
                        .child(
                            Button::new("zip-gallery-save")
                                .secondary()
                                .small()
                                .icon(Icon::new(Lucide::Download))
                                .label(tr(cx, "common:zip.downloadFile"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.download_entry(&active, window, cx);
                                })),
                        ),
                )
                .test_support()
                .into_any_element();
        }

        // Thumbnail grid mode (paged to bound memory & concurrent requests even for 90+ images).
        let total_pages = images.len().div_ceil(GALLERY_PAGE_SIZE).max(1);
        self.gallery_page = self.gallery_page.min(total_pages - 1);
        self.queue_gallery_page(window, cx);
        let start = self.gallery_page * GALLERY_PAGE_SIZE;
        let end = (start + GALLERY_PAGE_SIZE).min(images.len());

        let tiles: Vec<AnyElement> = images[start..end]
            .iter()
            .enumerate()
            .map(|(offset, entry)| {
                let global_pos = start + offset;
                let idx = entry.index;
                let thumb_body: AnyElement = match self.thumbs.get(&idx) {
                    Some(GalleryThumb::Ready(picture)) => img(picture.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    Some(GalleryThumb::Failed) => Icon::new(Lucide::Image)
                        .size_6()
                        .text_color(muted)
                        .into_any_element(),
                    _ => Spinner::new().color(muted).into_any_element(),
                };
                let label = if entry.name.is_empty() {
                    entry.raw_path.clone()
                } else {
                    entry.name.clone()
                };
                div()
                    .id(SharedString::from(format!("zip-gallery-tile-{idx}")))
                    .w(px(196.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(move |s| s.border_color(primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.gallery_preview = Some(global_pos);
                        this.prefetch_gallery_window(global_pos, window, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .h(px(128.))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(chip_bg.opacity(0.45))
                            .overflow_hidden()
                            .child(thumb_body),
                    )
                    .child(
                        div()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .truncate()
                                    .leading_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(foreground)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .leading_xs()
                                    .text_color(muted)
                                    .child(format_zip_bytes(entry.uncompressed_bytes)),
                            ),
                    )
                    .test_support()
                    .into_any_element()
            })
            .collect();

        let page_bar = (total_pages > 1).then(|| {
            let label = text_with(
                locale(cx),
                "common:zip.pageCounter",
                &[
                    ("current", &(self.gallery_page + 1).to_string()),
                    ("total", &total_pages.to_string()),
                ],
            );
            let page = self.gallery_page;
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .px_4()
                .py_2()
                .border_t_1()
                .border_color(border)
                .child(
                    Button::new("zip-gallery-prev-page")
                        .outline()
                        .small()
                        .disabled(page == 0)
                        .icon(Icon::new(Lucide::ChevronLeft))
                        .label(tr(cx, "common:zip.previousPage"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.gallery_page = this.gallery_page.saturating_sub(1);
                            this.queue_gallery_page(window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("zip-gallery-page-counter")
                        .leading_xs()
                        .text_color(muted)
                        .aria_label(label.clone())
                        .child(label)
                        .test_support(),
                )
                .child(
                    Button::new("zip-gallery-next-page")
                        .outline()
                        .small()
                        .disabled(page + 1 >= total_pages)
                        .icon(Icon::new(Lucide::ChevronRight))
                        .label(tr(cx, "common:zip.nextPage"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.gallery_page + 1 < total_pages {
                                this.gallery_page += 1;
                                this.queue_gallery_page(window, cx);
                                cx.notify();
                            }
                        })),
                )
        });

        div()
            .id("zip-gallery-grid")
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .id("zip-gallery-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.gallery_scroll)
                    .p_4()
                    .child(div().flex().flex_wrap().gap_3().children(tiles)),
            )
            .children(page_bar)
            .test_support()
            .into_any_element()
    }
}

impl Render for ZipViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            self.focused = true;
            self.before_focus = window.focused(cx);
            window.focus(&self.focus, cx);
        }

        let theme = cx.theme();
        let (background, border, muted, danger) = (
            theme.background,
            theme.border,
            theme.muted_foreground,
            theme.danger,
        );
        let size = window.viewport_size();
        let modal_w = (f32::from(size.width) - 48.).clamp(420., 960.);
        let modal_h = (f32::from(size.height) - 48.).clamp(360., 760.);

        let content: AnyElement = if self.loading {
            div()
                .id("zip-viewer-loading")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new().color(muted))
                .test_support()
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            div()
                .id("zip-viewer-error")
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .p_6()
                .child(
                    div()
                        .size_12()
                        .rounded_full()
                        .bg(danger.opacity(0.12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(danger)
                        .child(Icon::new(Lucide::TriangleAlert).size_6()),
                )
                .child(
                    div()
                        .max_w(px(440.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(tr(cx, "common:zip.cannotOpen")),
                        )
                        .child(
                            div()
                                .text_center()
                                .leading_sm()
                                .text_color(muted)
                                .child(err),
                        ),
                )
                .child(
                    Button::new("zip-error-download")
                        .primary()
                        .icon(Icon::new(Lucide::Download))
                        .label(tr(cx, "common:zip.downloadZip"))
                        .on_click(cx.listener(|this, _, window, cx| this.download_whole_zip(window, cx))),
                )
                .test_support()
                .into_any_element()
        } else if let Some(entry) = self.text_entry.clone() {
            self.render_text_preview(entry, cx)
        } else if self.tab == ViewerTab::Gallery {
            self.render_gallery_tab(window, cx)
        } else {
            self.render_files_tab(cx)
        };

        let notice = self.notice.clone().map(|msg| {
            div()
                .id("zip-viewer-notice")
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_2()
                .border_t_1()
                .border_color(danger.opacity(0.3))
                .bg(danger.opacity(0.08))
                .leading_xs()
                .text_color(danger)
                .child(msg)
                .child(
                    Button::new("zip-notice-dismiss")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::X))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        })),
                )
                .test_support()
        });

        let pdf = self.pdf_preview.as_ref().map(|(preview, _)| preview.clone());

        deferred(
            anchored().position(Point::default()).child(
                div()
                    .id("zip-viewer")
                    .track_focus(&self.focus)
                    .w(size.width)
                    .h(size.height)
                    .occlude()
                    .bg(gpui_kit::black().opacity(0.65))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if this.handle_key(event, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.close(window, cx)),
                    )
                    .child(
                        div()
                            .w(px(modal_w))
                            .h(px(modal_h))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(border)
                            .bg(background)
                            .shadow_xl()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(self.render_header(cx))
                            .child(div().flex_1().min_h_0().overflow_hidden().child(content))
                            .children(notice),
                    )
                    .children(pdf)
                    .test_support(),
            ),
        )
        .with_priority(2)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions};
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::ZipViewer;
    use crate::files::Opener;
    use crate::testing::{ok, sign_in, wait_until, FakeServer};
    use crate::workspace::Workspace;

    fn tiny_png() -> Vec<u8> {
        // Minimal valid 1x1 RGBA PNG generated cleanly via the `image` crate.
        let mut buf = Vec::new();
        let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    fn open_viewer_window(
        url: &str,
        file_name: &str,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<ZipViewer>) {
        let url = url.to_string();
        let file_name = file_name.to_string();
        cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1100.), px(780.)),
                })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| ZipViewer::new(url, file_name, window, cx))
            })
            .expect("open zip viewer window")
        })
    }

    fn open_workspace_handle(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
        cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1180.), px(780.)),
                })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx)))
                .expect("open workspace window")
        })
    }

    fn open_workspace_window(cx: &mut TestAppContext) -> AnyWindowHandle {
        open_workspace_handle(cx).0
    }

    fn on_screen(window: AnyWindowHandle, id: impl Into<gpui_kit::SharedString>, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id.clone()).is_some()
        })
        .unwrap()
    }

    fn label_of(window: AnyWindowHandle, id: impl Into<gpui_kit::SharedString>, cx: &mut TestAppContext) -> String {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(id.clone())
                .and_then(|found| found.label().map(str::to_string))
                .unwrap_or_default()
        })
        .unwrap()
    }

    fn click(window: AnyWindowHandle, id: impl Into<gpui_kit::SharedString>, cx: &mut TestAppContext) {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id.clone(), cx);
        })
        .unwrap();
    }

    fn stop_stream(cx: &mut TestAppContext) {
        cx.update(|cx| crate::backend::Backend::run(cx, |core| async move { core.stream().stop() }));
    }

    #[gpui_kit::test]
    fn zip_viewer_lists_filters_and_previews_active_text_safely(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/c1/attachments/a1/zip"))
                .respond_with(ok(json!({
                    "fileName": "bundle.zip",
                    "compressedBytes": 2048,
                    "uncompressedBytes": 400000,
                    "entryCount": 4,
                    "entries": [
                        {
                            "index": 0,
                            "rawPath": "shots/01.png",
                            "folder": "shots",
                            "name": "01.png",
                            "uncompressedBytes": 1200,
                            "compressedBytes": 600,
                            "kind": "image",
                            "contentType": "image/png"
                        },
                        {
                            "index": 1,
                            "rawPath": "docs/readme.md",
                            "folder": "docs",
                            "name": "readme.md",
                            "uncompressedBytes": 300000,
                            "compressedBytes": 1000,
                            "kind": "text",
                            "contentType": "text/plain; charset=utf-8"
                        },
                        {
                            "index": 2,
                            "rawPath": "../../evil/payload.html",
                            "folder": "../../evil",
                            "name": "payload.html",
                            "uncompressedBytes": 128,
                            "compressedBytes": 90,
                            "kind": "text",
                            "activeBlocked": true,
                            "contentType": "text/plain; charset=utf-8"
                        },
                        {
                            "index": 3,
                            "rawPath": "bin/data.bin",
                            "folder": "bin",
                            "name": "data.bin",
                            "uncompressedBytes": 512,
                            "compressedBytes": 256,
                            "kind": "binary",
                            "contentType": "application/octet-stream"
                        }
                    ]
                }))),
        );
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/c1/attachments/a1/zip/entry"))
                .and(query_param("index", "2"))
                .and(query_param("preview", "1"))
                .respond_with(ResponseTemplate::new(200).set_body_string("<script>alert(1)</script>")),
        );
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/c1/attachments/a1/zip/entry"))
                .and(query_param("index", "1"))
                .and(query_param("preview", "1"))
                .respond_with(ResponseTemplate::new(200).set_body_string("# Readme preview")),
        );
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/c1/attachments/a1/zip/entry"))
                .and(query_param("index", "2"))
                .and(query_param("download", "1"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"<html>safe-download</html>")),
        );
        server.install(cx);
        sign_in(cx);

        let (window, _) = open_viewer_window("/api/v1/dm/c1/attachments/a1/raw", "bundle.zip", cx);
        wait_until(cx, "entries appear", |cx| on_screen(window, "zip-entry-0", cx));
        assert!(on_screen(window, "zip-entry-1", cx));
        assert!(on_screen(window, "zip-entry-2", cx));
        assert!(on_screen(window, "zip-entry-3", cx));
        // Binary entries must not offer inline preview.
        assert!(!on_screen(window, "zip-entry-preview-3", cx));

        // Search input filters rows without shrinking the Input control.
        click(window, "zip-search-input", cx);
        cx.update_window(window, |_, window, cx| window.input("payload", cx)).unwrap();
        wait_until(cx, "filtered to matching entry", |cx| {
            on_screen(window, "zip-entry-2", cx) && !on_screen(window, "zip-entry-0", cx)
        });

        // Previewing active HTML shows plain text + active blocked warning notice.
        click(window, "zip-entry-preview-2", cx);
        wait_until(cx, "active text preview opens", |cx| {
            on_screen(window, "zip-text-preview", cx)
                && on_screen(window, "zip-text-active-notice", cx)
                && on_screen(window, "zip-text-body", cx)
        });

        // First Escape closes only the nested text preview.
        cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
        assert!(!on_screen(window, "zip-text-preview", cx));
        assert!(on_screen(window, "zip-viewer", cx));

        // Filter for "readme" and verify truncated notice on >256KB text entry.
        cx.update_window(window, |_, window, cx| {
            window.click("zip-search-input", cx);
            for _ in 0..10 {
                window.press("backspace", cx);
            }
            window.input("readme", cx);
        })
        .unwrap();
        wait_until(cx, "readme entry visible", |cx| on_screen(window, "zip-entry-1", cx));
        click(window, "zip-entry-preview-1", cx);
        wait_until(cx, "truncated notice visible", |cx| {
            on_screen(window, "zip-text-truncated-notice", cx) && on_screen(window, "zip-text-body", cx)
        });

        // Single-entry download sanitizes path traversal filenames.
        let dir = std::env::temp_dir().join(format!("cac-zip-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
        cx.update_window(window, |_, window, cx| {
            window.click("zip-search-input", cx);
            for _ in 0..10 {
                window.press("backspace", cx);
            }
            window.input("payload", cx);
        })
        .unwrap();
        wait_until(cx, "payload row visible", |cx| on_screen(window, "zip-entry-2", cx));
        click(window, "zip-entry-save-2", cx);
        assert!(cx.did_prompt_for_new_path());
        let saved_target = dir.join("payload.html");
        let chosen = saved_target.clone();
        cx.simulate_new_path_selection(move |_| Some(chosen));
        wait_until(cx, "single entry saved to disk", |_| saved_target.exists());
        assert_eq!(std::fs::read(&saved_target).unwrap(), b"<html>safe-download</html>");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui_kit::test]
    fn zip_viewer_gallery_steps_through_95_images_with_bounded_concurrency(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        let entries: Vec<serde_json::Value> = (0..95)
            .map(|i| {
                json!({
                    "index": i,
                    "rawPath": format!("shots/shot-{:03}.png", i + 1),
                    "folder": "shots",
                    "name": format!("shot-{:03}.png", i + 1),
                    "uncompressedBytes": 1024,
                    "compressedBytes": 512,
                    "kind": "image",
                    "contentType": "image/png"
                })
            })
            .collect();
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/c1/attachments/a95/zip"))
                .respond_with(ok(json!({
                    "fileName": "95-shots.zip",
                    "compressedBytes": 50000,
                    "uncompressedBytes": 97280,
                    "entryCount": 95,
                    "entries": entries
                }))),
        );
        let max_seen_in_flight = Arc::new(AtomicUsize::new(0));
        let active_requests = Arc::new(AtomicUsize::new(0));
        let png = tiny_png();
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/c1/attachments/a95/zip/entry"))
                .respond_with(move |_: &wiremock::Request| {
                    let now = active_requests.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen_in_flight.fetch_max(now, Ordering::SeqCst);
                    active_requests.fetch_sub(1, Ordering::SeqCst);
                    ResponseTemplate::new(200).set_body_bytes(png.clone())
                }),
        );
        server.install(cx);
        sign_in(cx);

        let (window, viewer) = open_viewer_window("/api/v1/dm/c1/attachments/a95/raw", "95-shots.zip", cx);
        wait_until(cx, "listing loaded", |cx| on_screen(window, "zip-tab-gallery", cx));
        click(window, "zip-tab-gallery", cx);
        wait_until(cx, "thumbnail grid loaded", |cx| on_screen(window, "zip-gallery-grid", cx));
        assert!(on_screen(window, "zip-gallery-tile-0", cx));
        assert!(!on_screen(window, "zip-gallery-tile-24", cx));

        // Verify bounded concurrency and bounded image cache even for 95 images.
        cx.update(|cx| {
            let v = viewer.read(cx);
            assert!(v.in_flight_thumb_count() <= 4);
            assert!(v.cached_thumb_count() <= 24);
        });

        // Page 2 shows tiles 24..48.
        click(window, "zip-gallery-next-page", cx);
        wait_until(cx, "page 2 tiles shown", |cx| on_screen(window, "zip-gallery-tile-24", cx));
        click(window, "zip-gallery-prev-page", cx);
        wait_until(cx, "back on page 1", |cx| on_screen(window, "zip-gallery-tile-0", cx));

        // Open full image preview and step smoothly with buttons and arrow keys.
        click(window, "zip-gallery-tile-0", cx);
        wait_until(cx, "full gallery stage opens", |cx| {
            on_screen(window, "zip-gallery-stage", cx) && on_screen(window, "zip-gallery-active-image", cx)
        });
        assert_eq!(label_of(window, "zip-gallery-counter", cx), "1 / 95");

        click(window, "zip-gallery-next", cx);
        wait_until(cx, "stepped to image 2", |cx| label_of(window, "zip-gallery-counter", cx) == "2 / 95");
        cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
        wait_until(cx, "stepped to image 3 via ArrowRight", |cx| {
            label_of(window, "zip-gallery-counter", cx) == "3 / 95"
        });
        cx.update_window(window, |_, window, cx| window.press("left", cx)).unwrap();
        wait_until(cx, "stepped back to image 2 via ArrowLeft", |cx| {
            label_of(window, "zip-gallery-counter", cx) == "2 / 95"
        });

        // Cache stays bounded at or below 24 decoded images.
        cx.update(|cx| assert!(viewer.read(cx).cached_thumb_count() <= 24));

        // Escape exits full preview back to thumbnail grid, then next Escape closes modal.
        cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
        assert!(on_screen(window, "zip-gallery-grid", cx));
        assert!(on_screen(window, "zip-viewer", cx));
    }

    #[gpui_kit::test]
    fn zip_viewer_surfaces_refusal_error_and_offers_full_download(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/posts/attachments/p1/zip"))
                .respond_with(ResponseTemplate::new(422).set_body_json(json!({
                    "success": false,
                    "error": "zip-too-large",
                    "message": "Too big"
                }))),
        );
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/posts/attachments/p1/raw"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"PK-full-zip")),
        );
        server.install(cx);
        sign_in(cx);

        let (window, _) = open_viewer_window("/api/v1/posts/attachments/p1/raw", "../../huge.zip", cx);
        wait_until(cx, "error panel shown", |cx| on_screen(window, "zip-viewer-error", cx));
        assert!(on_screen(window, "zip-error-download", cx));

        let dir = std::env::temp_dir().join(format!("cac-zip-err-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("huge.zip");
        let chosen = target.clone();
        click(window, "zip-error-download", cx);
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(move |_| Some(chosen));
        wait_until(cx, "full zip written", |_| target.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"PK-full-zip");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui_kit::test]
    fn zip_viewer_opens_pdf_entry_with_sanitized_opener_or_in_app_preview(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/notes/n1/attachments/a1/zip"))
                .respond_with(ok(json!({
                    "fileName": "docs.zip",
                    "compressedBytes": 1000,
                    "uncompressedBytes": 2000,
                    "entryCount": 1,
                    "entries": [{
                        "index": 0,
                        "rawPath": "../reports/spec.pdf",
                        "folder": "../reports",
                        "name": "spec.pdf",
                        "uncompressedBytes": 500,
                        "compressedBytes": 250,
                        "kind": "pdf",
                        "contentType": "application/pdf"
                    }]
                }))),
        );
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/notes/n1/attachments/a1/zip/entry"))
                .and(query_param("index", "0"))
                .and(query_param("download", "1"))
                .respond_with(
                    ResponseTemplate::new(200).set_body_bytes(crate::pdf_preview::tests::two_page_pdf()),
                ),
        );
        server.install(cx);
        sign_in(cx);

        let opened = Arc::new(Mutex::new(Vec::new()));
        let seen = opened.clone();
        cx.update(|cx| {
            cx.set_global(Opener(Arc::new(move |path| {
                seen.lock().unwrap().push(path.to_path_buf());
            })));
        });

        let (window, _) = open_viewer_window("/api/v1/notes/n1/attachments/a1/raw", "docs.zip", cx);
        wait_until(cx, "pdf entry visible", |cx| on_screen(window, "zip-entry-preview-0", cx));
        click(window, "zip-entry-preview-0", cx);
        wait_until(cx, "opener receives sanitized pdf", |_| !opened.lock().unwrap().is_empty());
        let saved = opened.lock().unwrap().pop().unwrap();
        assert_eq!(saved.file_name().unwrap().to_string_lossy(), "spec.pdf");
        if let Some(parent) = saved.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }

    #[gpui_kit::test]
    fn clicking_zip_in_task_opens_zip_viewer_instead_of_dumping_to_disk(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        let org = json!({ "id": "o1", "name": "Org", "slug": "org", "role": "member", "memberCount": 1, "createdAt": "2026-06-09T12:00:00Z" });
        server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([{
            "id": "sp1", "orgId": "o1", "name": "Space", "color": "#888", "kind": null,
            "folders": [], "lists": [{ "id": "l1", "spaceId": "sp1", "folderId": null, "name": "Tasks" }], "people": []
        }]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/chat/latest")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([{
            "id": "t1", "createdAt": "2026-11-14T20:00:00Z", "updatedAt": "2026-11-14T20:00:00Z",
            "listId": "l1", "seq": 1, "title": "Zip task", "status": "pending", "priority": "medium", "tags": [], "assignees": []
        }]))));

        let mut detail: serde_json::Value =
            serde_json::from_str(include_str!("../../core/tests/fixtures/task_detail.json")).unwrap();
        detail["task"]["id"] = json!("t1");
        detail["task"]["listId"] = json!("l1");
        detail["attachments"] = json!([{
            "id": "a1",
            "itemId": "t1",
            "url": "/api/v1/tasks/t1/attachments/a1/raw",
            "fileName": "deliverable.zip",
            "contentType": "application/zip",
            "bytes": 2048
        }]);
        server.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/t1")).respond_with(ok(detail)));
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/tasks/t1/attachments/a1/zip"))
                .respond_with(ok(json!({
                    "fileName": "deliverable.zip",
                    "compressedBytes": 2048,
                    "uncompressedBytes": 4096,
                    "entryCount": 1,
                    "entries": [{
                        "index": 0,
                        "rawPath": "summary.txt",
                        "folder": "",
                        "name": "summary.txt",
                        "uncompressedBytes": 120,
                        "compressedBytes": 80,
                        "kind": "text",
                        "contentType": "text/plain; charset=utf-8"
                    }]
                }))),
        );
        server.install(cx);
        sign_in(cx);

        let window = open_workspace_window(cx);
        wait_until(cx, "workspace loaded", |cx| {
            cx.update(|cx| crate::backend::Backend::snapshot(cx).read(cx).orgs.current_org_id.is_some())
        });
        cx.update(|cx| crate::backend::Backend::run(cx, |core| async move { core.tasks().open("t1").await }));
        wait_until(cx, "task zip attachment visible", |cx| on_screen(window, "task-file-a1", cx));

        click(window, "task-file-a1", cx);
        wait_until(cx, "zip viewer modal opens", |cx| {
            on_screen(window, "zip-viewer", cx) && on_screen(window, "zip-entry-0", cx)
        });
        assert_eq!(server.hits("/api/v1/tasks/t1/attachments/a1/raw"), 0);
        stop_stream(cx);
    }

    #[gpui_kit::test]
    fn clicking_zip_in_dm_and_media_tab_opens_zip_viewer(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        let org = json!({ "id": "o1", "name": "Org", "slug": "org", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" });
        server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([{
            "id": "sp1", "orgId": "o1", "name": "General", "color": "#888", "kind": "general",
            "folders": [], "lists": [], "people": []
        }]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/chat/unread")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/chat/latest")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(ok(json!([{
            "conversationId": "dm1",
            "orgId": "o1",
            "userId": "u2",
            "username": "bob",
            "name": "Bob",
            "unread": 0,
            "lastMessageAt": "2026-12-20T01:00:00Z",
            "lastBody": "[screenshots.zip](/api/v1/dm/dm1/attachments/a-dm/raw)",
            "lastAuthorId": "u2",
            "otherReadAt": "2026-12-20T01:00:01Z"
        }]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/dm/dm1/messages")).respond_with(ok(json!([{
            "id": "m1",
            "conversationId": "dm1",
            "authorUserId": "u2",
            "authorName": "Bob",
            "body": "[screenshots.zip](/api/v1/dm/dm1/attachments/a-dm/raw)",
            "createdAt": "2026-12-20T01:00:00Z",
            "updatedAt": "2026-12-20T01:00:00Z",
            "reactions": []
        }]))));
        server.mount(Mock::given(method("POST")).respond_with(ok(json!(null))));
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/dm/dm1/attachments/a-dm/zip"))
                .respond_with(ok(json!({
                    "fileName": "screenshots.zip",
                    "compressedBytes": 1024,
                    "uncompressedBytes": 2048,
                    "entryCount": 1,
                    "entries": [{
                        "index": 0,
                        "rawPath": "shot.png",
                        "folder": "",
                        "name": "shot.png",
                        "uncompressedBytes": 2048,
                        "compressedBytes": 1024,
                        "kind": "image",
                        "contentType": "image/png"
                    }]
                }))),
        );
        server.install(cx);
        sign_in(cx);

        let window = open_workspace_window(cx);
        wait_until(cx, "workspace loaded", |cx| {
            cx.update(|cx| crate::backend::Backend::snapshot(cx).read(cx).orgs.current_org_id.is_some())
        });
        cx.update(|cx| {
            crate::backend::Backend::run(cx, |core| async move {
                core.open_link("/dm?c=dm1").await;
            });
        });

        let file_id = "thread-file-/api/v1/dm/dm1/attachments/a-dm/raw";
        wait_until(cx, "DM zip file row appears", |cx| on_screen(window, file_id, cx));
        click(window, file_id, cx);
        wait_until(cx, "zip viewer opens from DM", |cx| {
            on_screen(window, "zip-viewer", cx) && on_screen(window, "zip-entry-0", cx)
        });
        assert_eq!(server.hits("/api/v1/dm/dm1/attachments/a-dm/raw"), 0);
        stop_stream(cx);
    }

    #[gpui_kit::test]
    fn clicking_zip_in_media_tab_opens_zip_viewer(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        let org = json!({ "id": "o1", "name": "Org", "slug": "org", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" });
        server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([{
            "id": "g", "orgId": "o1", "name": "General", "color": "#888", "kind": "general",
            "folders": [], "lists": [], "people": []
        }]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/chat/unread")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/chat/latest")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/g/chat")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/g/recordings/policy")).respond_with(ok(json!({ "enabled": false, "active": null }))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/g/chat/media")).respond_with(ok(json!({
            "items": [{
                "id": "z1",
                "url": "/api/v1/task-spaces/g/chat/attachments/az1/raw",
                "fileName": "media-pack.zip",
                "contentType": "application/zip",
                "bytes": 1024,
                "postedAt": "2026-12-20T01:00:00Z",
                "authorName": "Ana"
            }]
        }))));
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/task-spaces/g/chat/attachments/az1/zip"))
                .respond_with(ok(json!({
                    "fileName": "media-pack.zip",
                    "compressedBytes": 1024,
                    "uncompressedBytes": 2048,
                    "entryCount": 1,
                    "entries": [{
                        "index": 0,
                        "rawPath": "media.txt",
                        "folder": "",
                        "name": "media.txt",
                        "uncompressedBytes": 128,
                        "compressedBytes": 64,
                        "kind": "text",
                        "contentType": "text/plain; charset=utf-8"
                    }]
                }))),
        );
        server.mount(Mock::given(method("POST")).respond_with(ok(json!(null))));
        server.install(cx);
        sign_in(cx);

        let window = open_workspace_window(cx);
        wait_until(cx, "workspace loaded", |cx| {
            cx.update(|cx| crate::backend::Backend::snapshot(cx).read(cx).orgs.current_org_id.is_some())
        });
        cx.update(|cx| {
            crate::backend::Backend::run(cx, |core| async move {
                core.open_link("/chat?space=g").await;
            });
        });

        wait_until(cx, "media tab visible", |cx| on_screen(window, "conversation-tab-media", cx));
        click(window, "conversation-tab-media", cx);
        wait_until(cx, "media zip tile visible", |cx| on_screen(window, "media-z1", cx));
        click(window, "media-z1", cx);
        wait_until(cx, "zip viewer opens from media tab", |cx| {
            on_screen(window, "zip-viewer", cx) && on_screen(window, "zip-entry-0", cx)
        });
        assert_eq!(label_of(window, "zip-viewer-title", cx), "media-pack.zip");
        assert_eq!(server.hits("/api/v1/task-spaces/g/chat/attachments/az1/raw"), 0);
        stop_stream(cx);
    }

    #[gpui_kit::test]
    fn wall_note_and_doc_zip_links_open_zip_viewer(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        let org = json!({ "id": "o1", "name": "Org", "slug": "org", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" });
        server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([{
            "id": "sp1", "orgId": "o1", "name": "Space", "color": "#888", "kind": null,
            "folders": [], "lists": [], "people": []
        }]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/chat/latest")).respond_with(ok(json!([]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(ok(json!([]))));

        for zip_path in [
            "/api/v1/posts/attachments/p1/zip",
            "/api/v1/notes/n1/attachments/a1/zip",
            "/api/v1/docs/d1/attachments/a2/zip",
        ] {
            server.mount(
                Mock::given(method("GET"))
                    .and(path(zip_path))
                    .respond_with(ok(json!({
                        "fileName": "pack.zip",
                        "compressedBytes": 512,
                        "uncompressedBytes": 1024,
                        "entryCount": 1,
                        "entries": [{
                            "index": 0,
                            "rawPath": "info.txt",
                            "folder": "",
                            "name": "info.txt",
                            "uncompressedBytes": 64,
                            "compressedBytes": 40,
                            "kind": "text",
                            "contentType": "text/plain; charset=utf-8"
                        }]
                    }))),
            );
        }
        server.install(cx);
        sign_in(cx);

        let (window, workspace) = open_workspace_handle(cx);
        wait_until(cx, "workspace loaded", |cx| {
            cx.update(|cx| crate::backend::Backend::snapshot(cx).read(cx).orgs.current_org_id.is_some())
        });

        // 1. Wall post markdown link handler (`WallView::follow_link`).
        cx.update_window(window, |_, window, cx| {
            let wall = workspace.read(cx).wall.downgrade();
            crate::wall::WallView::follow_link(
                "/api/v1/posts/attachments/p1/raw",
                "Check [wall-pack.zip](/api/v1/posts/attachments/p1/raw)",
                wall,
                window,
                cx,
            );
        })
        .unwrap();
        wait_until(cx, "zip viewer opens from wall post link", |cx| {
            on_screen(window, "zip-viewer", cx) && on_screen(window, "zip-entry-0", cx)
        });
        assert_eq!(label_of(window, "zip-viewer-title", cx), "wall-pack.zip");
        assert_eq!(server.hits("/api/v1/posts/attachments/p1/raw"), 0);
        cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
        assert!(!on_screen(window, "zip-viewer", cx));

        // 2. Note markdown link handler (`notes::follow_link`).
        cx.update_window(window, |_, window, cx| {
            let notes = workspace.read(cx).notes.downgrade();
            crate::notes::follow_link(
                "/api/v1/notes/n1/attachments/a1/raw",
                "Check [note-pack.zip](/api/v1/notes/n1/attachments/a1/raw)",
                notes,
                window,
                cx,
            );
        })
        .unwrap();
        wait_until(cx, "zip viewer opens from note link", |cx| {
            on_screen(window, "zip-viewer", cx) && on_screen(window, "zip-entry-0", cx)
        });
        assert_eq!(label_of(window, "zip-viewer-title", cx), "note-pack.zip");
        assert_eq!(server.hits("/api/v1/notes/n1/attachments/a1/raw"), 0);
        cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
        assert!(!on_screen(window, "zip-viewer", cx));

        // 3. Doc / doc-page markdown link handler (`DocsView::follow_link_in`).
        cx.update_window(window, |_, window, cx| {
            let docs = workspace.read(cx).docs.downgrade();
            crate::docs::DocsView::follow_link_in(
                "/api/v1/docs/d1/attachments/a2/raw",
                "Check [doc-pack.zip](/api/v1/docs/d1/attachments/a2/raw)",
                Some(docs),
                window,
                cx,
            );
        })
        .unwrap();
        wait_until(cx, "zip viewer opens from doc link", |cx| {
            on_screen(window, "zip-viewer", cx) && on_screen(window, "zip-entry-0", cx)
        });
        assert_eq!(label_of(window, "zip-viewer-title", cx), "doc-pack.zip");
        assert_eq!(server.hits("/api/v1/docs/d1/attachments/a2/raw"), 0);
        cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
        assert!(!on_screen(window, "zip-viewer", cx));

        stop_stream(cx);
    }
}

