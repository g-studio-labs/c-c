//! La pestaña Provisioning de un servidor (`ServerProvision.tsx`): aplicar
//! un playbook de Ansible desde esta máquina. La carpeta del proyecto
//! primero (el manifiesto, la plantilla y los playbooks se leen de ella);
//! luego el playbook, y con un manifiesto v2 se ensaya y se pide (el
//! protocolo, también en persona); con uno v1, se aplica a mano. A la
//! derecha la salida, la bandeja de peticiones y lo aplicado.
//!
//! El orden de las llamadas y lo que se apunta en cac son del core; aquí, las
//! preguntas antes de tocar nada, los campos y la pintura.

use cac_core::{provision_phrase, time_ago, ManualInputs, PackagePlaybook, PlatformState, PlaybookInfo, ProvisionError, ProvisionRun, ProvisionState, ProvisioningPackage, RunEnd, Server};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::log_view::LogBox;
use crate::theme::Leading as _;

use super::guide::{target, PageGuide, Targets};
use super::provision_config::ConfigPanel;
use super::provision_engine::engine;
use super::provision_requests::RequestsPanel;
use super::services::pill;

const FORM_WIDTH: f32 = 420.;

pub struct ProvisionView {
    project: Entity<InputState>,
    /// La contraseña de sudo (v1). Se vacía en cuanto se lanza: no se queda
    /// en pantalla más de lo necesario.
    become_password: Entity<InputState>,
    extra: Entity<TextareaState>,
    /// Un campo por variable del playbook elegido (v1), y de cuál son.
    vars: Vec<(String, Entity<InputState>)>,
    vars_of: Option<String>,
    /// La carpeta que ya se puso en el campo y se leyó.
    project_shown: Option<String>,
    /// Para qué playbook, versión de la config y carpeta se calculó lo que
    /// falta: si cambia cualquiera, se vuelve a calcular.
    gaps_for: Option<(String, i64, String)>,
    /// Lo mismo para la versión fijada de un paquete: su hash y la config.
    declared_for: Option<(String, i64)>,
    /// Cómo acabó lo último que se pidió: la frase y si falló.
    line: Option<(String, bool)>,
    /// La ejecución del historial cuya config aplicada se mira.
    open_run: Option<String>,
    logs: LogBox,
    /// La config del servidor y la bandeja de peticiones, del servidor de
    /// esta vista (`servers.rs` la rehace al cambiar de servidor).
    config: Option<Entity<ConfigPanel>>,
    requests: Option<Entity<RequestsPanel>>,
    pub(crate) guide: Entity<PageGuide>,
    /// Si la persona abrió o cerró la carpeta; sin tocar, lo decide lo que hay.
    folder_open: Option<bool>,
    /// El paquete y la versión que se miran, antes de fijarlos.
    chosen_package: Option<String>,
    chosen_seq: Option<i64>,
    _subscriptions: Vec<Subscription>,
}

impl ProvisionView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let project = cx.new(|cx| InputState::new(window, cx).placeholder("~/projects/ansible/contabo"));
        let become_password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let extra = cx.new(|cx| TextareaState::new(window, cx).placeholder("nombre=valor").auto_grow(2, 6));
        let mut subscriptions = vec![cx.subscribe_in(&project, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.project_typed(window, cx);
            }
        })];
        for notify in [cx.subscribe(&become_password, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })] {
            subscriptions.push(notify);
        }
        subscriptions.push(cx.subscribe(&extra, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        ProvisionView {
            project,
            become_password,
            extra,
            vars: Vec::new(),
            vars_of: None,
            project_shown: None,
            gaps_for: None,
            declared_for: None,
            line: None,
            open_run: None,
            logs: LogBox::new(),
            config: None,
            requests: None,
            guide: guide_with_examples(cx),
            folder_open: None,
            chosen_package: None,
            chosen_seq: None,
            _subscriptions: subscriptions,
        }
    }

    fn project_typed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let mut typed = self.project.read(cx).value().trim().to_string();
        // El motor no expande `~`, y es lo que propone el propio campo.
        if let (Some(rest), Ok(home)) = (typed.strip_prefix("~/"), std::env::var("HOME")) {
            typed = format!("{}/{rest}", home.trim_end_matches('/'));
        }
        let current = Backend::snapshot(cx).read(cx).platform.provision.as_ref().map(|p| p.project_dir.clone());
        if current.as_deref() != Some(typed.as_str()) {
            self.use_project(typed, cx);
        }
    }

    fn use_project(&mut self, dir: String, cx: &mut Context<Self>) {
        self.project_shown = Some(dir.clone());
        self.gaps_for = None;
        let engine = engine(cx);
        Backend::run(cx, move |core| async move {
            core.platform().set_project_dir(&dir);
            core.platform().load_project(engine).await;
        });
    }

    /// Sin carpeta recordada, la de casa: sin ella, el diálogo abre donde
    /// esté el proceso.
    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(dir) = paths.into_iter().next() else { return };
            let dir = dir.to_string_lossy().into_owned();
            this.update_in(cx, |this, window, cx| {
                this.project.update(cx, |input, cx| input.set_value(dir.clone(), window, cx));
                this.use_project(dir, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Los campos de las variables del playbook elegido, uno por variable.
    fn sync_vars(&mut self, playbook: Option<&PlaybookInfo>, window: &mut Window, cx: &mut Context<Self>) {
        let id = playbook.map(|p| p.id.clone());
        if self.vars_of == id {
            return;
        }
        self.vars_of = id;
        self.vars = playbook
            .map(|playbook| {
                playbook
                    .vars
                    .iter()
                    .filter(|var| var.from.is_none())
                    .map(|var| {
                        let secret = var.secret;
                        let input = cx.new(|cx| InputState::new(window, cx).masked(secret));
                        self._subscriptions.push(cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
                                cx.notify();
                            }
                        }));
                        (var.name.clone(), input)
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    fn value_of(&self, name: &str, cx: &App) -> String {
        self.vars.iter().find(|(known, _)| known == name).map(|(_, input)| input.read(cx).value().to_string()).unwrap_or_default()
    }

    fn ask(&mut self, title: String, body: String, confirm: String, window: &mut Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) {
        let cancel = tr(cx, "common:servers.cancel");
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                this.update_in(cx, |this, window, cx| then(this, window, cx)).ok();
            }
        })
        .detach();
    }

    /// Lo que se pide al core, con su fallo dicho debajo.
    fn launch(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(cac_core::Core) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), ProvisionError>> + Send>> + Send + 'static,
        done_key: &'static str,
    ) {
        self.line = None;
        cx.notify();
        let answer = Backend::ask(cx, work);
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.line = Some(match result {
                    Ok(()) => (tr(cx, done_key), false),
                    Err(error) => (provision_phrase(locale(cx), &error, "common:misc.errSave"), true),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Manifiesto v2: ensayar es lo que se hace en persona. Por cada
    /// playbook se abre una petición y se corre su ensayo, que no cambia
    /// nada; lo aprueba un admin en la bandeja.
    fn rehearse(&mut self, server: &Server, provision: &ProvisionState, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let manifest = provision.project.as_ref().and_then(|p| p.manifest.as_ref());
        let pinned = provision.pinned();
        let name_of = |id: &String| match pinned {
            Some(_) => provision.package_playbooks().iter().find(|p| &p.id == id).map(|p| p.name.clone()),
            None => manifest.and_then(|m| m.playbook(id)).map(|p| p.name.clone()),
        };
        let names: Vec<String> = ids.iter().map(|id| name_of(id).unwrap_or_else(|| id.clone())).collect();
        let seq = provision.effective.as_ref().map(|e| e.config_seq).unwrap_or_default();
        let language = locale(cx);
        let title = cac_core::text_with(language, "common:provision.rehearseTitle", &[("playbook", &names.join(" → ")), ("server", &server.name)]);
        let mut body = cac_core::text_with(language, "common:provision.rehearseBody", &[("seq", &seq.to_string()), ("files", &ids.join(" → "))]);
        if let Some(pinned) = pinned {
            body = [body, package_notice(provision, &pinned.hash, cx)].join(" ");
        }
        let engine = engine(cx);
        self.ask(title, body, tr(cx, "common:provision.rehearse"), window, cx, move |this, _, cx| {
            this.launch(cx, move |core| Box::pin(async move { core.platform().rehearse(engine, &ids).await }), "common:provision.rehearsed");
        });
    }

    /// Manifiesto v1: se aplica a mano, preguntando qué y contra qué.
    fn run_manual(&mut self, server: &Server, provision: &ProvisionState, playbook: &PlaybookInfo, window: &mut Window, cx: &mut Context<Self>) {
        let (extra, _) = cac_core::parse_extra_vars(&self.extra.read(cx).value());
        let names: Vec<String> = playbook.vars.iter().map(|v| v.name.clone()).chain(extra.into_iter().map(|(name, _)| name)).collect();
        let language = locale(cx);
        let target = if provision.limit.is_empty() { tr(cx, "common:provision.allHosts") } else { provision.limit.clone() };
        let title = cac_core::text_with(language, "common:provision.confirmTitle", &[("playbook", &playbook.name), ("server", &server.name)]);
        let vars = if names.is_empty() { "—".to_string() } else { names.join(", ") };
        let body = cac_core::text_with(language, "common:provision.confirmBody", &[("file", &playbook.file), ("target", &target), ("vars", &vars)]);
        let engine = engine(cx);
        self.ask(title, body, tr(cx, "common:provision.run"), window, cx, move |this, window, cx| {
            let inputs = ManualInputs {
                values: this.vars.iter().map(|(name, input)| (name.clone(), input.read(cx).value().to_string())).collect(),
                extra: this.extra.read(cx).value().to_string(),
                become_password: this.become_password.read(cx).value().to_string(),
            };
            this.become_password.update(cx, |input, cx| input.set_value("", window, cx));
            this.launch(cx, move |core| Box::pin(async move { core.platform().run_manual(engine, inputs).await }), "common:provision.done");
        });
    }

    /// De dónde salen los playbooks: un paquete fijado o, como opción
    /// avanzada, una carpeta de esta máquina.
    fn source_card(&mut self, server: &Server, provision: &ProvisionState, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let note = |id: &'static str, color: Hsla, text: String| div().id(id).aria_label(text.clone()).leading_xs().text_color(color).child(text).test_support();
        let pinned = provision.pinned().cloned();
        let mut body = div().flex().flex_col().gap_2();
        if provision.packages_failed {
            body = body.child(note("provision-packages-failed", danger, tr(cx, "common:provisionSource.loadFailed"))).child(
                Button::new("provision-packages-retry").outline().small().label(tr(cx, "common:provisionSource.retry")).on_click(|_, _, cx| Backend::run(cx, |core| async move { core.platform().load_packages().await })),
            );
        }
        match &provision.packages {
            None if !provision.packages_failed => body = body.child(note("provision-packages-loading", muted, tr(cx, "common:provisionSource.loading"))),
            None => {}
            Some(packages) if packages.is_empty() && pinned.is_none() => {
                body = body
                    .child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:provisionSource.emptyTitle")))
                    .child(note("provision-packages-empty", muted, tr(cx, "common:provisionSource.emptyBody")));
            }
            Some(packages) => body = body.child(self.package_choice(server, provision, packages, busy, cx)),
        }
        if pinned.is_none() {
            let open = self.folder_open.unwrap_or_else(|| !provision.project_dir.is_empty() || provision.packages.as_ref().is_none_or(|p| p.is_empty()));
            body = body.child(
                Button::new("provision-folder-toggle")
                    .link()
                    .small()
                    .icon(Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight }))
                    .label(tr(cx, "common:provisionSource.useFolder"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.folder_open = Some(!open);
                        cx.notify();
                    })),
            );
            if open {
                body = body.child(note("provision-folder-lead", muted, tr(cx, "common:provisionSource.folderLead"))).child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().id("provision-project").flex_1().child(Input::new(&self.project)).test_support())
                        .child(
                            Button::new("provision-pick")
                                .outline()
                                .small()
                                .icon(Icon::new(Lucide::FolderOpen))
                                .tooltip(tr(cx, "common:provision.pick"))
                                .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
                        ),
                );
            }
            let project = provision.project.as_ref().filter(|p| p.dir == provision.project_dir);
            let tools = project.and_then(|p| p.tools.as_ref());
            body = body
                .children(tools.filter(|t| !t.platform_supported).map(|t| note("provision-unsupported", danger, t.reason.clone())))
                .children(tools.filter(|t| t.platform_supported && t.ansible_playbook.is_none()).map(|_| note("provision-no-ansible", danger, tr(cx, "common:provision.noAnsible"))))
                .children(project.and_then(|p| p.error.clone()).map(|error| note("provision-manifest-error", danger, error)))
                .children(project.and_then(|p| p.manifest.as_ref()).filter(|m| m.discovered).map(|_| note("provision-no-manifest", muted, tr(cx, "common:provision.noManifest"))));
        }
        card("provision-project-card", tr(cx, "common:provisionSource.title"), body.into_any_element(), cx)
    }

    fn package_choice(&mut self, server: &Server, provision: &ProvisionState, packages: &[ProvisioningPackage], busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, warning, border, accent) = (theme.muted_foreground, theme.warning, theme.border, theme.accent);
        let pinned = provision.pinned().cloned();
        let package_id = self.chosen_package.clone().or_else(|| pinned.as_ref().map(|p| p.id.clone()));
        let looked = provision.package.as_ref().filter(|p| Some(&p.id) == package_id.as_ref());
        let latest = looked.and_then(|p| p.versions.first()).map(|v| v.seq);
        let pinned_here = pinned.as_ref().filter(|p| Some(&p.id) == package_id.as_ref()).map(|p| p.seq);
        let seq = self.chosen_seq.or(pinned_here).or(latest);
        let newest_of_pinned = pinned.as_ref().and_then(|p| packages.iter().find(|known| known.id == p.id)?.current.as_ref().map(|v| v.seq).filter(|&newest| newest > p.seq));
        let chip = |id: String, label: String, chosen: bool| {
            div()
                .id(SharedString::from(id))
                .aria_label(label.clone())
                .px_2()
                .py_1()
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .when(chosen, |chip| chip.bg(accent))
                .child(label)
        };
        let mut body = div().flex().flex_col().gap_2().leading_sm();
        if let Some(pinned) = &pinned {
            let text = cac_core::text_with(locale(cx), "common:provisionSource.pinned", &[("name", &pinned.name), ("seq", &pinned.seq.to_string())]);
            body = body.child(div().id("provision-pinned").aria_label(text.clone()).child(text).test_support());
        }
        if let Some(newest) = newest_of_pinned {
            let text = cac_core::text_with(locale(cx), "common:provisionSource.newer", &[("seq", &newest.to_string())]);
            body = body.child(div().id("provision-newer").aria_label(text.clone()).leading_xs().text_color(warning).child(text).test_support());
        }
        let names = packages.iter().map(|package| {
            let id = package.id.clone();
            chip(format!("provision-package-{id}"), package.name.clone(), Some(&package.id) == package_id.as_ref())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen_package = Some(id.clone());
                    this.chosen_seq = None;
                    let id = id.clone();
                    Backend::run(cx, move |core| async move { core.platform().open_package(&id).await });
                    cx.notify();
                }))
                .test_support()
        });
        body = body.child(div().leading_xs().text_color(muted).child(tr(cx, "common:provisionSource.package"))).child(div().flex().flex_wrap().gap_1().children(names.collect::<Vec<_>>()));
        if let Some(package) = looked {
            let versions = package.versions.iter().map(|version| {
                let number = version.seq;
                let label = [format!("v{number}"), if Some(number) == latest { tr(cx, "common:provisionSource.latest") } else { String::new() }, version.note.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                chip(format!("provision-package-version-{number}"), label, Some(number) == seq)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chosen_seq = Some(number);
                        cx.notify();
                    }))
                    .test_support()
            });
            body = body.child(div().leading_xs().text_color(muted).child(tr(cx, "common:provisionSource.version"))).child(div().flex().flex_wrap().gap_1().children(versions.collect::<Vec<_>>()));
        }
        let why = if !provision.permissions.edit_config {
            Some("common:provisionSource.adminOnly")
        } else if busy {
            Some("common:provisionSource.busy")
        } else if package_id.is_none() {
            Some("common:provisionSource.pickFirst")
        } else if seq.is_none() {
            Some("common:provisionSource.noVersions")
        } else if pinned_here == seq {
            Some("common:provisionSource.alreadyPinned")
        } else {
            None
        };
        let name = packages.iter().find(|p| Some(&p.id) == package_id.as_ref()).map(|p| p.name.clone()).unwrap_or_default();
        let pin_label = match seq {
            Some(seq) => cac_core::text_with(locale(cx), "common:provisionSource.pin", &[("seq", &seq.to_string())]),
            None => tr(cx, "common:provisionSource.pinNone"),
        };
        let server_name = server.name.clone();
        let pin = Button::new("provision-pin").primary().small().label(pin_label.clone()).disabled(why.is_some()).on_click(cx.listener(move |this, _, window, cx| {
            let (Some(id), Some(seq)) = (package_id.clone(), seq) else { return };
            let language = locale(cx);
            let number = seq.to_string();
            let title = cac_core::text_with(language, "common:provisionSource.pinTitle", &[("name", &name), ("seq", &number), ("server", &server_name)]);
            let note = cac_core::text_with(language, "common:provisionSource.note", &[("name", &name), ("seq", &number)]);
            this.ask(title, tr(cx, "common:provisionSource.pinBody"), pin_label.clone(), window, cx, move |this, _, cx| {
                this.chosen_package = None;
                this.chosen_seq = None;
                this.launch(cx, move |core| Box::pin(async move { core.platform().pin_package(&id, seq, &note).await }), "common:provisionSource.saved");
            });
        }));
        let server_name = server.name.clone();
        let unpin = (pinned.is_some() && provision.permissions.edit_config).then(|| {
            Button::new("provision-unpin").outline().small().label(tr(cx, "common:provisionSource.unpin")).disabled(busy).on_click(cx.listener(move |this, _, window, cx| {
                let title = cac_core::text_with(locale(cx), "common:provisionSource.unpinTitle", &[("server", &server_name)]);
                let note = tr(cx, "common:provisionSource.unpinNote");
                this.ask(title, tr(cx, "common:provisionSource.unpinBody"), tr(cx, "common:provisionSource.unpin"), window, cx, move |this, _, cx| {
                    this.chosen_package = None;
                    this.chosen_seq = None;
                    this.launch(cx, move |core| Box::pin(async move { core.platform().unpin_package(&note).await }), "common:provisionSource.saved");
                });
            }))
        });
        body = body.child(div().flex().flex_wrap().gap_2().child(pin).children(unpin));
        body.children(why.map(|key| {
            let text = tr(cx, key);
            div().id("provision-pin-why").aria_label(text.clone()).leading_xs().text_color(muted).child(text).test_support()
        }))
        .into_any_element()
    }

    /// Los playbooks de la versión fijada.
    fn package_card(&self, server: &Server, state: &PlatformState, provision: &ProvisionState, targets: &Targets, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let playbooks = provision.package_playbooks();
        let chosen = playbooks.iter().find(|p| p.id == provision.playbook_id).or_else(|| playbooks.first());
        let mut body = div().flex().flex_col().gap_2().child(playbook_chips(playbooks, chosen, cx));
        match chosen {
            Some(playbook) => {
                if !playbook.description.is_empty() {
                    body = body.child(div().leading_xs().text_color(muted).child(playbook.description.clone()));
                }
                body = body.children(risk_help(&playbook.risk, cx));
            }
            None => body = body.child(div().leading_xs().text_color(muted).child(tr(cx, "common:provisionSource.noPlaybooks"))),
        }
        let output = state.provision_output.as_ref().filter(|out| out.server_id == server.id);
        let busy = state.provision_output.as_ref().is_some_and(|out| out.running);
        let loading = provision.package_playbooks().is_empty()
            && !provision.packages_failed
            && !provision.package.as_ref().zip(provision.pinned()).is_some_and(|(package, pinned)| package.id == pinned.id);
        let declared = provision.declared.as_ref().filter(|d| provision.pinned().is_some_and(|p| p.hash == d.hash));
        let language = locale(cx);
        // Lo que le impide correr esos playbooks, además de lo del botón.
        let package_why = |ids: &[String]| -> Option<String> {
            let gaps = |pick: fn(&cac_core::PlanGaps) -> &Vec<String>| {
                let mut names: Vec<String> = Vec::new();
                for name in ids.iter().filter_map(|id| declared?.gaps.get(id)).flat_map(pick) {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
                names
            };
            if declared.is_some_and(|d| d.failed) {
                return Some(cac_core::text(language, "common:provisionSource.manifestFailed"));
            }
            let missing = cac_core::missing_phrase(language, &gaps(|g| &g.vars), &gaps(|g| &g.secrets));
            if !missing.is_empty() {
                Some(missing)
            } else if !provision.effective.as_ref().is_some_and(|e| e.config_seq > 0) {
                Some(cac_core::text(language, "common:provision.why.noConfig"))
            } else {
                declared.is_none().then(|| cac_core::text(language, "common:provision.why.checking"))
            }
        };
        let blocked = if !provision.permissions.run {
            Some(tr(cx, "common:provisionSource.adminOnly"))
        } else if loading {
            Some(tr(cx, "common:provisionSource.loadingVersions"))
        } else if chosen.is_none() {
            Some(tr(cx, "common:provisionSource.noPlaybooks"))
        } else if busy {
            Some(tr(cx, "common:provision.why.busy"))
        } else {
            None
        };
        let why = blocked.clone().or_else(|| chosen.and_then(|p| package_why(std::slice::from_ref(&p.id))));
        let template = provision.effective.as_ref().map(|e| e.playbooks.clone()).unwrap_or_default();
        let template_why = blocked.or_else(|| package_why(&template));
        let text = why.clone().unwrap_or_else(|| tr(cx, "common:provisionSource.prepares"));
        let id = chosen.map(|playbook| playbook.id.clone());
        let (run_server, run_provision) = (server.clone(), provision.clone());
        let rehearsing = state.provision_output.as_ref().is_some_and(|out| out.running && out.kind == cac_core::RunKind::Rehearse);
        let preparing = state.provision_output.as_ref().is_some_and(|out| out.running && out.preparing);
        let label = tr(cx, if preparing { "common:provisionSource.preparing" } else if rehearsing { "common:provision.rehearsing" } else if busy { "common:provision.running" } else { "common:provision.rehearse" });
        let whole = (template.len() > 1).then(|| {
            let (server, provision, ids) = (server.clone(), provision.clone(), template.clone());
            Button::new("provision-rehearse-template").outline().small().label(tr(cx, "common:provision.rehearseTemplate")).disabled(template_why.is_some()).on_click(cx.listener(move |this, _, window, cx| {
                this.rehearse(&server, &provision, ids.clone(), window, cx);
            }))
        });
        let retry = (provision.packages_failed || declared.is_some_and(|d| d.failed)).then(|| {
            Button::new("provision-package-retry").outline().small().label(tr(cx, "common:provisionSource.retry")).on_click(cx.listener(|this, _, _, cx| {
                this.declared_for = None;
                let engine = engine(cx);
                Backend::run(cx, |core| async move { core.platform().retry_package(engine).await });
                cx.notify();
            }))
        });
        let cancel = output.is_some_and(|out| out.cancellable).then(|| {
            Button::new("provision-cancel").danger().small().label(tr(cx, "common:provision.cancel")).on_click(cx.listener(|_, _, _, cx| {
                let engine = engine(cx);
                Backend::run(cx, |core| async move { core.platform().cancel_run(engine).await });
            }))
        });
        body = body.child(target(
            targets,
            "rehearse",
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(retry)
                .child(rehearse_button(label).disabled(why.is_some()).on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(id) = &id {
                        this.rehearse(&run_server, &run_provision, vec![id.clone()], window, cx);
                    }
                })))
                .children(whole)
                .children(cancel)
                .child(div().id("provision-why").aria_label(text.clone()).leading_xs().text_color(muted).child(text).test_support()),
        ));
        card("provision-playbook-card", tr(cx, "common:provision.playbook"), body.into_any_element(), cx)
    }

    fn playbook_card(&mut self, server: &Server, state: &PlatformState, provision: &ProvisionState, targets: &Targets, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let project = provision.project.as_ref().filter(|p| p.dir == provision.project_dir)?;
        let manifest = project.manifest.as_ref().filter(|m| !m.playbooks.is_empty())?;
        let playbook = provision.playbook()?.clone();
        self.sync_vars(if manifest.is_v2() { None } else { Some(&playbook) }, window, cx);
        let theme = cx.theme();
        let (muted, danger, border, accent, mono) = (theme.muted_foreground, theme.danger, theme.border, theme.accent, theme.mono_font_family.clone());
        let output = state.provision_output.as_ref();
        let busy = output.is_some_and(|out| out.running);
        let has_ansible = project.tools.as_ref().is_some_and(|t| t.ansible_playbook.is_some());
        let v2 = manifest.is_v2();

        let choices = manifest.playbooks.iter().map(|choice| {
            let id = choice.id.clone();
            div()
                .id(SharedString::from(format!("provision-playbook-{}", choice.id)))
                .aria_label(choice.name.clone())
                .px_2()
                .py_1()
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .when(choice.id == playbook.id, |row| row.bg(accent))
                .hover(|style| style.bg(accent.opacity(0.4)))
                .child(choice.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    Backend::core(cx).platform().choose_playbook(&id);
                    this.gaps_for = None;
                    cx.notify();
                }))
                .test_support()
        });

        let mut body = div().flex().flex_col().gap_2().child(div().flex().flex_wrap().gap_1().leading_sm().children(choices));
        if !playbook.description.is_empty() {
            body = body.child(div().leading_xs().text_color(muted).child(playbook.description.clone()));
        }
        body = body.children(playbook.risk.as_deref().and_then(|risk| risk_help(risk, cx)));
        // Por qué no se puede correr: un botón apagado siempre lo dice.
        let why = if busy {
            Some(tr(cx, "common:provision.why.busy"))
        } else if !has_ansible {
            Some(tr(cx, "common:provision.why.noAnsible"))
        } else {
            None
        };
        let can_run;
        let mut blocked_by = None;
        if v2 {
            let effective = provision.effective.as_ref();
            let gaps = project.gaps.as_ref().filter(|_| project.gaps_of == playbook.id);
            let config_line = match effective.filter(|e| e.config_seq > 0) {
                Some(e) => {
                    let host = format!("{}@{}:{}", e.connection.ssh_user, e.connection.host, e.connection.ssh_port);
                    let text = cac_core::text_with(locale(cx), "common:provision.withConfig", &[("seq", &e.config_seq.to_string()), ("host", &host)]);
                    div().id("provision-with-config").aria_label(text.clone()).child(text)
                }
                None => {
                    let text = tr(cx, "common:provision.noConfig");
                    div().id("provision-no-config").aria_label(text.clone()).child(text)
                }
            };
            body = body.child(config_line.leading_xs().text_color(muted).test_support());
            if let Some(gaps) = gaps {
                if !gaps.vars.is_empty() {
                    body = body.child(div().id("provision-missing-vars").leading_xs().text_color(danger).child(cac_core::text_with(locale(cx), "common:provision.missingVars", &[("names", &gaps.vars.join(", "))])).test_support());
                }
                if !gaps.secrets.is_empty() {
                    body = body.child(div().id("provision-missing-secrets").leading_xs().text_color(danger).child(cac_core::text_with(locale(cx), "common:provision.missingSecrets", &[("names", &gaps.secrets.join(", "))])).test_support());
                }
            }
            can_run = has_ansible && !busy && effective.is_some_and(|e| e.config_seq > 0) && gaps.is_some_and(|g| g.is_empty());
            if !effective.is_some_and(|e| e.config_seq > 0) {
                blocked_by = Some(tr(cx, "common:provision.why.noConfig"));
            } else if gaps.is_none() {
                blocked_by = Some(tr(cx, "common:provision.why.checking"));
            } else if gaps.is_some_and(|g| !g.is_empty()) {
                blocked_by = Some(tr(cx, "common:provision.why.missing"));
            }
        } else {
            body = body.child(self.manual_fields(&playbook, project, provision, cx));
            let (_, bad) = cac_core::parse_extra_vars(&self.extra.read(cx).value());
            let missing = playbook.vars.iter().any(|v| v.required && v.from.is_none() && self.value_of(&v.name, cx).trim().is_empty());
            let needs_password = playbook.become_sudo && playbook.become_password_ref.is_none();
            let password = !self.become_password.read(cx).value().is_empty();
            can_run = has_ansible && !busy && !missing && bad.is_empty() && (!needs_password || password);
            if missing {
                let names = playbook.vars.iter().filter(|v| v.required && v.from.is_none() && self.value_of(&v.name, cx).trim().is_empty()).map(|v| v.name.clone()).collect::<Vec<_>>().join(", ");
                blocked_by = Some(cac_core::text_with(locale(cx), "common:provision.why.vars", &[("names", &names)]));
            } else if !bad.is_empty() {
                blocked_by = Some(tr(cx, "common:provision.why.extra"));
            } else if needs_password && !password {
                blocked_by = Some(tr(cx, "common:provision.why.sudo"));
            }
        }

        let permitted = provision.permissions.run;
        let label = if busy { tr(cx, "common:provision.running") } else { tr(cx, if v2 { "common:provision.rehearse" } else { "common:provision.run" }) };
        let (run_server, run_provision, run_playbook) = (server.clone(), provision.clone(), playbook.clone());
        let template = provision.effective.as_ref().filter(|e| v2 && e.playbooks.len() > 1).map(|e| {
            let ids = e.playbooks.clone();
            let ready = has_ansible && !busy && e.missing.is_empty();
            let (server, provision) = (server.clone(), provision.clone());
            Button::new("provision-rehearse-template")
                .outline()
                .small()
                .icon(Icon::new(Lucide::ListOrdered))
                .label(tr(cx, "common:provision.rehearseTemplate"))
                .tooltip(ids.join(" → "))
                .disabled(!ready)
                .on_click(cx.listener(move |this, _, window, cx| this.rehearse(&server, &provision, ids.clone(), window, cx)))
        });
        let running_here = output.is_some_and(|out| out.running && out.server_id == server.id);
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(permitted, |row| {
                row.child(
                    Button::new("provision-run")
                        .primary()
                        .small()
                        .icon(Icon::new(Lucide::Play))
                        .label(label)
                        .disabled(!can_run)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if v2 {
                                this.rehearse(&run_server, &run_provision, vec![run_playbook.id.clone()], window, cx);
                            } else {
                                this.run_manual(&run_server, &run_provision, &run_playbook, window, cx);
                            }
                        })),
                )
                .children(template)
            })
            .when(running_here, |row| {
                row.child(Button::new("provision-cancel").danger().small().icon(Icon::new(Lucide::Square)).label(tr(cx, "common:provision.cancel")).on_click(|_, _, cx| {
                    let engine = engine(cx);
                    Backend::run(cx, move |core| async move { core.platform().cancel_run(engine).await });
                }))
            });
        let _ = mono;
        let why = why.or(blocked_by).filter(|_| permitted && !can_run);
        body = body
            .child(target(targets, "rehearse", buttons))
            .children(why.map(|text| div().id("provision-why").aria_label(text.clone()).leading_xs().text_color(muted).child(text).test_support()))
            .child(div().leading_xs().text_color(muted).child(tr(cx, "common:provision.redactionNote")));
        Some(card("provision-playbook-card", tr(cx, "common:provision.playbook"), body.into_any_element(), cx))
    }

    /// v1: contra qué, las variables, la contraseña de sudo y las extra.
    fn manual_fields(&self, playbook: &PlaybookInfo, project: &cac_core::ProjectInfo, provision: &ProvisionState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, danger, border, accent, mono) = (theme.muted_foreground, theme.danger, theme.border, theme.accent, theme.mono_font_family.clone());
        let mut groups: Vec<String> = project.hosts.iter().flat_map(|h| h.groups.clone()).collect();
        groups.sort();
        groups.dedup();
        let all = format!("{}{}", tr(cx, "common:provision.allHosts"), playbook.hosts.as_ref().map(|h| format!(" ({h})")).unwrap_or_default());
        let mut targets = vec![(String::new(), all)];
        targets.extend(groups.into_iter().map(|g| (g.clone(), cac_core::text_with(locale(cx), "common:provision.group", &[("name", &g)]))));
        targets.extend(project.hosts.iter().map(|h| (h.name.clone(), format!("{}{}", h.name, h.ansible_host.as_ref().map(|a| format!(" → {a}")).unwrap_or_default()))));
        let target_chips = targets.into_iter().map(|(value, label)| {
            let chosen = value == provision.limit;
            let id = if value.is_empty() { "provision-target-all".to_string() } else { format!("provision-target-{value}") };
            div()
                .id(SharedString::from(id))
                .aria_label(label.clone())
                .px_2()
                .py_0p5()
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .when(chosen, |chip| chip.bg(accent))
                .child(label)
                .on_click(move |_, _, cx| Backend::core(cx).platform().set_limit(&value))
                .test_support()
        });
        let fields = playbook.vars.iter().map(|var| {
            let label = format!("{}{}", var.name, if var.required && var.from.is_none() { " *" } else { "" });
            let control = match (&var.from, self.vars.iter().find(|(name, _)| name == &var.name)) {
                (Some(reference), _) => div().px_2().py_1().rounded(px(6.)).border_1().border_color(border).font_family(mono.clone()).text_xs().text_color(muted).truncate().child(cac_core::text_with(locale(cx), "common:provision.fromOp", &[("ref", reference)])).into_any_element(),
                (None, Some((_, input))) => Input::new(input).into_any_element(),
                (None, None) => div().into_any_element(),
            };
            div()
                .id(SharedString::from(format!("provision-var-{}", var.name)))
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_family(mono.clone()).text_xs().child(label))
                .child(control)
                .when(!var.description.is_empty(), |field| field.child(div().leading_xs().text_color(muted).child(var.description.clone())))
                .test_support()
        });
        let needs_password = playbook.become_sudo && playbook.become_password_ref.is_none();
        let (_, bad) = cac_core::parse_extra_vars(&self.extra.read(cx).value());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().leading_xs().child(tr(cx, "common:provision.target")))
            .child(div().flex().flex_wrap().gap_1().leading_xs().children(target_chips))
            .children(fields)
            .when(needs_password, |column| {
                column.child(
                    div()
                        .id("provision-become")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().leading_xs().child(tr(cx, "common:provision.becomePassword")))
                        .child(Input::new(&self.become_password))
                        .test_support(),
                )
            })
            .when_some(playbook.become_password_ref.clone().filter(|_| playbook.become_sudo), |column, reference| {
                column.child(div().leading_xs().text_color(muted).child(cac_core::text_with(locale(cx), "common:provision.becomeFromOp", &[("ref", &reference)])))
            })
            .child(
                div()
                    .id("provision-extra")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().leading_xs().child(tr(cx, "common:provision.extraVars")))
                    .child(Textarea::new(&self.extra))
                    .test_support(),
            )
            .when(!bad.is_empty(), |column| {
                column.child(div().id("provision-bad-vars").leading_xs().text_color(danger).child(cac_core::text_with(locale(cx), "common:provision.badVars", &[("lines", &bad.join(", "))])).test_support())
            })
            .into_any_element()
    }

    fn output(&self, server: &Server, state: &PlatformState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (danger, mono) = (theme.danger, theme.mono_font_family.clone());
        let output = state.provision_output.as_ref().filter(|out| out.server_id == server.id);
        let lines = output.map(|out| out.lines.clone()).unwrap_or_default();
        let ended = output.and_then(|out| out.ended).map(|end| {
            let (key, color) = match end {
                RunEnd::Succeeded => ("common:provision.status.succeeded", theme.success),
                RunEnd::Failed => ("common:provision.status.failed", danger),
                RunEnd::Cancelled => ("common:provision.status.cancelled", theme.muted_foreground),
            };
            let text = tr(cx, key);
            div().id("provision-output-status").aria_label(text.clone()).child(pill(text, color.opacity(0.15), color)).test_support()
        });
        let error = output.and_then(|out| out.error.clone()).map(|error| div().id("provision-output-error").leading_xs().text_color(danger).child(error).test_support());
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().items_center().gap_2().child(div().font_weight(FontWeight::MEDIUM).leading_sm().child(tr(cx, "common:provision.output"))).children(ended))
            .children(error)
            .when(output.is_some_and(|out| out.running && out.preparing), |column| {
                let lines = ["common:provisionSource.preparingOutput", "common:provisionSource.serverUntouched"].map(|key| tr(cx, key));
                column.child(div().id("provision-output-preparing").aria_label(lines.join(" ")).flex().flex_col().gap_1().children(lines.map(|line| div().leading_xs().child(line))).test_support())
            })
            .child(self.logs.render("provision-output", &lines, tr(cx, "common:provision.noOutput"), mono))
            .into_any_element()
    }

    fn history(&self, provision: &ProvisionState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, mono) = (theme.muted_foreground, theme.border, theme.mono_font_family.clone());
        let title = div().font_weight(FontWeight::MEDIUM).leading_sm().child(tr(cx, "common:provision.history"));
        if provision.runs.is_empty() {
            return div().flex().flex_col().gap_1().child(title).child(div().id("provision-no-history").leading_sm().text_color(muted).child(tr(cx, "common:provision.noHistory")).test_support()).into_any_element();
        }
        let rows = provision.runs.iter().map(|run| self.history_row(run, cx));
        let _ = mono;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(title)
            .child(div().id("provision-history").flex().flex_col().rounded(px(8.)).border_1().border_color(border).leading_sm().children(rows).test_support())
            .into_any_element()
    }

    fn history_row(&self, run: &ProvisionRun, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, mono) = (theme.muted_foreground, theme.border, theme.mono_font_family.clone());
        let (bg, fg) = match run.status.as_str() {
            "succeeded" => (theme.success.opacity(0.15), theme.success),
            "failed" => (theme.danger.opacity(0.15), theme.danger),
            "running" => (theme.secondary, theme.secondary_foreground),
            _ => (theme.border, theme.muted_foreground),
        };
        let status = tr(cx, &run.status_key());
        let open = self.open_run.as_deref() == Some(run.id.as_str());
        let who = [run.started_by_name.clone(), time_ago(&run.started_at, &chrono::Local::now(), locale(cx))].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        let config = (run.config_seq > 0).then(|| {
            let id = run.id.clone();
            Button::new(SharedString::from(format!("provision-run-config-{}", run.id)))
                .link()
                .xsmall()
                .label(cac_core::text_with(locale(cx), "common:provision.configVersion", &[("seq", &run.config_seq.to_string())]))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_run = if this.open_run.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                    cx.notify();
                }))
        });
        let applied = run.applied_text().filter(|_| open).map(|text| {
            div()
                .id(SharedString::from(format!("provision-applied-{}", run.id)))
                .aria_label(text.clone())
                .p_2()
                .rounded(px(6.))
                .bg(theme.muted)
                .font_family(mono.clone())
                .text_xs()
                .children(text.lines().map(|line| div().whitespace_nowrap().child(line.to_string())).collect::<Vec<_>>())
                .test_support()
        });
        div()
            .id(SharedString::from(format!("provision-run-{}", run.id)))
            .aria_label(status.clone())
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(pill(status, bg, fg))
                    .child(div().font_family(mono.clone()).text_xs().child(run.playbook.clone()))
                    .when(!run.target.is_empty(), |row| row.child(div().text_xs().text_color(muted).child(format!("→ {}", run.target))))
                    .children(config)
                    .when(run.source == "cli", |row| row.child(pill(tr(cx, "common:provision.fromTerminal"), theme.border, muted)))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(muted).child(who)),
            )
            .when(run.status == "cancelled", |column| column.child(div().text_xs().text_color(muted).child(tr(cx, "common:provision.cancelledHelp"))))
            .when(!run.summary.is_empty(), |column| column.child(div().font_family(mono.clone()).text_xs().text_color(muted).children(run.summary.lines().map(|line| div().whitespace_nowrap().child(line.to_string())).collect::<Vec<_>>())))
            .children(applied)
            .test_support()
            .into_any_element()
    }
}

fn playbook_chips(playbooks: &[PackagePlaybook], chosen: Option<&PackagePlaybook>, cx: &App) -> Div {
    let (border, accent) = (cx.theme().border, cx.theme().accent);
    let choices = playbooks.iter().map(|playbook| {
        let id = playbook.id.clone();
        div()
            .id(SharedString::from(format!("provision-playbook-{id}")))
            .aria_label(playbook.name.clone())
            .px_2()
            .py_1()
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .when(chosen.is_some_and(|c| c.id == playbook.id), |row| row.bg(accent))
            .child(playbook.name.clone())
            .on_click(move |_, _, cx| Backend::core(cx).platform().choose_playbook(&id))
            .test_support()
    });
    div().flex().flex_wrap().gap_1().leading_sm().children(choices.collect::<Vec<_>>())
}

fn rehearse_button(label: String) -> Button {
    Button::new("provision-run").primary().small().icon(Icon::new(Lucide::Play)).label(label)
}

/// Lo que se avisa antes de correr desde un paquete.
pub(crate) fn package_notice(provision: &ProvisionState, hash: &str, cx: &App) -> String {
    let mut notice = tr(cx, "common:provisionSource.prepares");
    if provision.package_version(hash).is_some_and(|version| version.source == "mcp") {
        notice = [notice, tr(cx, "common:provisionSource.byToken")].join(" ");
    }
    notice
}

/// Qué hace un playbook según su riesgo, en una frase.
fn risk_help(risk: &str, cx: &App) -> Option<AnyElement> {
    let key = match risk {
        "read" => "common:provision.riskHelp.read",
        "change" => "common:provision.riskHelp.change",
        "destructive" => "common:provision.riskHelp.destructive",
        _ => return None,
    };
    let text = tr(cx, key);
    Some(div().id("provision-risk-help").aria_label(text.clone()).leading_xs().text_color(cx.theme().muted_foreground).child(text).test_support().into_any_element())
}

/// Una tarjeta con título, como las de la app de Tauri.
pub(crate) fn card(id: &'static str, title: String, body: AnyElement, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(title))
        .child(body)
        .test_support()
        .into_any_element()
}

impl Render for ProvisionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = Backend::snapshot(cx).read(cx).platform.clone();
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let Some(server) = state.open_server.as_ref().and_then(|id| state.servers.iter().find(|server| &server.id == id)).cloned() else {
            return div().into_any_element();
        };
        let Some(provision) = state.provision.clone().filter(|p| p.server_id == server.id) else {
            return div().id("provision-loading").leading_sm().text_color(muted).child(tr(cx, "common:servers.loading")).test_support().into_any_element();
        };
        // La carpeta recordada de esta máquina: al entrar se pone en el campo
        // y se lee.
        if self.project_shown.is_none() {
            self.project_shown = Some(provision.project_dir.clone());
            let dir = provision.project_dir.clone();
            self.project.update(cx, |input, cx| input.set_value(dir.clone(), window, cx));
            if !dir.is_empty() && provision.project.is_none() {
                let engine = engine(cx);
                Backend::run(cx, move |core| async move { core.platform().load_project(engine).await });
            }
        }
        let wanted = provision.playbook().map(|p| (p.id.clone(), provision.effective.as_ref().map(|e| e.config_seq).unwrap_or_default(), provision.project_dir.clone()));
        let v2 = provision.project.as_ref().and_then(|p| p.manifest.as_ref()).is_some_and(|m| m.is_v2());
        if v2 && provision.pinned().is_none() && provision.effective.is_some() && wanted.is_some() && self.gaps_for != wanted {
            self.gaps_for = wanted;
            let engine = engine(cx);
            Backend::run(cx, move |core| async move { core.platform().refresh_gaps(engine).await });
        }
        let declared = provision.pinned().zip(provision.effective.as_ref()).map(|(p, e)| (p.hash.clone(), e.config_seq));
        if declared.is_some() && self.declared_for != declared {
            self.declared_for = declared;
            let engine = engine(cx);
            Backend::run(cx, move |core| async move { core.platform().load_declared(engine).await });
        }
        let line = self.line.clone().map(|(phrase, failed)| div().id("provision-line").aria_label(phrase.clone()).leading_xs().text_color(if failed { danger } else { muted }).child(phrase).test_support());
        let error = provision.error.clone().map(|error| div().id("provision-error").leading_xs().text_color(danger).child(error).test_support());
        let busy = state.provision_output.as_ref().is_some_and(|out| out.running);
        // Se ofrece cuando ya se sabe qué hay en pantalla.
        let ready = provision.config.is_some() || provision.error.is_some();
        self.guide.update(cx, |guide, cx| guide.sync(ready, busy, window, cx));
        let targets = self.guide.read(cx).targets.clone();
        let source = self.source_card(&server, &provision, busy, cx);
        let playbook = if provision.pinned().is_some() {
            Some(self.package_card(&server, &state, &provision, &targets, cx))
        } else {
            self.playbook_card(&server, &state, &provision, &targets, window, cx)
        };
        let playbook = playbook.unwrap_or_else(|| {
            let text = tr(cx, "common:provisionSource.choosePlaybooks");
            div().id("provision-choose").aria_label(text.clone()).leading_xs().text_color(muted).child(text).test_support().into_any_element()
        });
        let server_id = server.id.clone();
        let config = self.config.get_or_insert_with(|| cx.new(|cx| ConfigPanel::new(server_id.clone(), window, cx))).clone();
        let requests = self.requests.get_or_insert_with(|| cx.new(|cx| RequestsPanel::new(server_id, window, cx))).clone();
        let left = div()
            .w(px(FORM_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .child(target(&targets, "source", source))
            .child(target(&targets, "playbook", playbook))
            .children(line)
            .child(target(&targets, "config", config));
        let output = self.output(&server, &state, cx);
        let history = self.history(&provision, cx);
        let right = div().flex_1().min_w_0().flex().flex_col().gap_4().child(target(&targets, "output", output)).child(target(&targets, "requests", requests)).child(target(&targets, "history", history));
        div().id("server-provision").flex().flex_col().gap_3().child(self.guide.clone()).children(error).child(div().flex().items_start().gap_4().child(left).child(right)).test_support().into_any_element()
    }
}

#[path = "provision_examples.rs"]
mod examples;
use examples::guide_with_examples;
