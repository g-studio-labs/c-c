//! Salir de la app, y el menú de la app en macOS.
//!
//! En macOS Cmd+Q no es del sistema: lo hace la app, con un menú que tenga
//! «Salir» y la tecla atada a esa acción. Sin las dos cosas la tecla no hacía
//! nada (command-and-control-615). Salir es `cx.quit()`, que corre los
//! `on_app_quit` de la app: la voz cuelga y suelta el micrófono y la cámara
//! (`voice_engine::hang_up_on_exit`) y provisioning se para.
//!
//! Cerrar la última ventana en macOS **no** sale: GPUI deja la app viva sin
//! ventana, como casi toda app de Mac, y la llamada se cuelga
//! (`hang_up_on_exit`). En Linux y Windows sí sale. Para salir en Mac,
//! Cmd+Q o «Salir» del menú.

use gpui_kit::*;

use crate::identity::APP_NAME;
use crate::lang::tr;
use crate::system::Os;

actions!(cac_app, [Quit, About, HideApp, HideOthers, ShowAll]);

/// Los textos del menú, ya en el idioma de ahora.
#[derive(PartialEq)]
pub struct Labels {
    pub about: String,
    pub hide: String,
    pub hide_others: String,
    pub show_all: String,
    pub services: String,
    pub quit: String,
}

impl Labels {
    pub fn read(cx: &App) -> Labels {
        let named = |key: &str| tr(cx, key).replace("{{name}}", APP_NAME);
        Labels {
            about: named("common:appMenu.about"),
            hide: named("common:appMenu.hide"),
            hide_others: named("common:appMenu.hideOthers"),
            show_all: named("common:appMenu.showAll"),
            services: named("common:appMenu.services"),
            quit: named("common:appMenu.quit"),
        }
    }
}

/// El menú de la app: «Acerca de», Servicios, Ocultar y Salir.
pub fn menus(labels: &Labels) -> Vec<Menu> {
    vec![Menu::new(APP_NAME).items([
        MenuItem::action(labels.about.clone(), About),
        MenuItem::separator(),
        MenuItem::os_submenu(labels.services.clone(), SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action(labels.hide.clone(), HideApp),
        MenuItem::action(labels.hide_others.clone(), HideOthers),
        MenuItem::action(labels.show_all.clone(), ShowAll),
        MenuItem::separator(),
        MenuItem::action(labels.quit.clone(), Quit),
    ])]
}

/// Las teclas. En Linux y Windows `ctrl-q` no choca con nada de la app ni de
/// sus componentes (`app_menu::tests::ctrl_q_collides_with_nothing_else`).
pub fn bindings(os: Os) -> Vec<KeyBinding> {
    match os {
        Os::MacOs => vec![
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
        ],
        Os::Linux | Os::Windows => vec![KeyBinding::new("ctrl-q", Quit, None)],
    }
}

pub fn install(os: Os, labels: &Labels, cx: &mut App) {
    cx.on_action(|_: &Quit, cx| quit(cx));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &About, cx| show_about(cx));
    cx.bind_keys(bindings(os));
    if os == Os::MacOs {
        cx.set_menus(menus(labels));
    }
}

/// La ventana principal, con la sesión que ya hay.
pub fn open_main_window(cx: &mut App) {
    let options = crate::identity::main_window_options(cx);
    let _ = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| crate::shell::Shell::new(window, cx)));
}

/// Con la última ventana cerrada (en macOS la app sigue viva), el clic en el
/// Dock reabre la ventana principal, con la misma sesión. Con alguna ventana
/// abierta no hace nada: no se duplica.
pub fn reopen_if_windowless(cx: &mut App, open: impl FnOnce(&mut App)) {
    if cx.windows().is_empty() {
        open(cx);
    }
}

/// El menú se vuelve a poner si cambia el idioma de quien está dentro.
pub fn follow_language(os: Os, cx: &mut App) {
    if os != Os::MacOs {
        return;
    }
    let Some(backend) = cx.try_global::<crate::backend::Backend>().map(|_| crate::backend::Backend::snapshot(cx)) else { return };
    let mut shown = Labels::read(cx);
    cx.observe(&backend, move |_, cx| {
        let now = Labels::read(cx);
        if now != shown {
            cx.set_menus(menus(&now));
            shown = now;
        }
    })
    .detach();
}

/// Sale por la rutina del sistema, que corre los `on_app_quit`. La plataforma
/// de pruebas no sale ni los corre: ahí sólo se cuenta (como `Fronted` en
/// `notifier.rs`), y que `cx.quit()` los corre lo prueba
/// `voice_engine::tests::closing_the_last_window_or_quitting_hangs_up`.
fn quit(cx: &mut App) {
    #[cfg(test)]
    {
        let asked = cx.try_global::<Quits>().map_or(0, |quits| quits.0);
        cx.set_global(Quits(asked + 1));
    }
    cx.quit();
}

#[cfg(test)]
struct Quits(usize);
#[cfg(test)]
impl Global for Quits {}

fn show_about(cx: &mut App) {
    let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
    let version = tr(cx, "common:appMenu.version").replace("{{version}}", env!("CARGO_PKG_VERSION"));
    let ok = tr(cx, "common:action.close");
    let _ = window.update(cx, |_, window, cx| {
        let _ = window.prompt(PromptLevel::Info, APP_NAME, Some(&version), &[ok.as_str()], cx);
    });
}

#[cfg(test)]
mod tests {
    use super::{install, menus, Labels, Os, Quit, Quits};
    use gpui_kit::{AnyWindowHandle, AppContext, EmptyView, Menu, OwnedMenu, OwnedMenuItem, TestAppContext, WindowOptions};

    fn labels() -> Labels {
        let l = |text: &str| text.to_string();
        Labels { about: l("About"), hide: l("Hide"), hide_others: l("Hide Others"), show_all: l("Show All"), services: l("Services"), quit: l("Quit") }
    }

    fn window(cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.update(|cx| cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| EmptyView)).expect("open test window")).into()
    }

    /// Despachar `Quit` pide salir por la rutina del sistema (la que corre los
    /// `on_app_quit`).
    ///
    /// Rotura que atrapa: que `Quit` no haga nada (Cmd+Q seguiría muerto), o
    /// que cierre por otro camino (`process::exit`) saltándose los
    /// `on_app_quit`: la llamada seguiría con el micrófono abierto.
    #[gpui_kit::test]
    fn dispatching_quit_asks_the_system_to_quit(cx: &mut TestAppContext) {
        cx.update(|cx| install(Os::MacOs, &labels(), cx));
        let window = window(cx);
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        assert_eq!(asked(cx), 1, "Quit no pidió salir");
    }

    fn asked(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| cx.try_global::<Quits>().map_or(0, |quits| quits.0))
    }

    /// La tecla llega a la acción: Cmd+Q en macOS, Ctrl+Q fuera.
    ///
    /// Roturas que atrapa: no atar la tecla (el caso de Diego); atarla a otra
    /// combinación; atar `ctrl-q` en macOS o `cmd-q` donde no hay Cmd.
    #[test]
    fn the_quit_key_is_bound_per_system() {
        for (os, key, quits) in [(Os::MacOs, "cmd-q", true), (Os::MacOs, "ctrl-q", false), (Os::Linux, "ctrl-q", true), (Os::Windows, "ctrl-q", true), (Os::Linux, "cmd-q", false)] {
            let mut cx = TestAppContext::single();
            cx.update(|cx| install(os, &labels(), cx));
            let window = window(&mut cx);
            cx.simulate_keystrokes(window, key);
            cx.run_until_parked();
            assert_eq!(asked(&mut cx) == 1, quits, "{key} en {os:?}");
        }
    }

    fn quit_item(menus: Vec<OwnedMenu>) -> bool {
        menus.iter().flat_map(|menu| menu.items.iter()).any(|item| matches!(item, OwnedMenuItem::Action { name, action, .. } if name == "Quit" && action.partial_eq(&Quit)))
    }

    /// El menú de la app en macOS tiene «Salir», y está puesto.
    ///
    /// Roturas que atrapa: quitar «Salir» del menú (sin ella macOS no pasa la
    /// tecla a la app), ligarla a otra acción, o no poner el menú.
    #[gpui_kit::test]
    fn the_menu_has_quit_and_is_installed_on_macos(cx: &mut TestAppContext) {
        assert!(quit_item(menus(&labels()).into_iter().map(Menu::owned).collect()));
        cx.update(|cx| install(Os::MacOs, &labels(), cx));
        let installed = cx.update(|cx| cx.get_menus()).unwrap_or_default();
        assert!(quit_item(installed), "el menú de la app no se puso con «Salir»");
    }

    /// `quit` termina en `cx.quit()`: la plataforma de pruebas no lo deja ver.
    ///
    /// Rotura que atrapa: quitar la llamada y dejar sólo el contador.
    #[test]
    fn quit_ends_in_the_system_routine() {
        let source = include_str!("app_menu.rs");
        let body = source.split("fn quit(cx: &mut App) {").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(body.trim_end().ends_with("cx.quit();"));
    }

    /// El clic en el Dock sin ventanas abre la principal; con una abierta, no.
    ///
    /// Roturas que atrapa: no reabrir nunca (la app queda viva sin ventana),
    /// o reabrir siempre (una ventana duplicada por cada clic en el Dock).
    #[gpui_kit::test]
    fn the_dock_reopens_the_main_window_only_when_there_is_none(cx: &mut TestAppContext) {
        let opened = |cx: &mut TestAppContext| {
            let mut count = 0;
            cx.update(|cx| super::reopen_if_windowless(cx, |_| count += 1));
            count
        };
        assert_eq!(opened(cx), 1, "sin ventanas no se reabrió");
        window(cx);
        assert_eq!(opened(cx), 0, "con una ventana abierta se reabrió");
    }

    /// Fuera de macOS no hay barra de menús que poner.
    ///
    /// Rotura que atrapa: poner el menú también en Linux y Windows.
    #[gpui_kit::test]
    fn there_is_no_menu_outside_macos(cx: &mut TestAppContext) {
        cx.update(|cx| install(Os::Linux, &labels(), cx));
        let installed = cx.update(|cx| cx.get_menus()).unwrap_or_default();
        assert!(installed.is_empty());
    }

    /// Ninguna otra parte de la app ata `ctrl-q`.
    ///
    /// Rotura que atrapa: que alguien ate `ctrl-q` a otra cosa en el código
    /// de la app y el atajo de salir choque.
    #[test]
    fn ctrl_q_collides_with_nothing_else() {
        let this_file = include_str!("app_menu.rs");
        let sources = [include_str!("workspace.rs"), include_str!("shell.rs"), include_str!("composer.rs"), include_str!("editor.rs")];
        let needle = ["ctrl", "-q"].concat();
        assert!(sources.iter().all(|source| !source.contains(&needle)), "otra parte de la app ya usa {needle}");
        assert!(this_file.contains(&needle));
    }

    fn quit_name(cx: &mut TestAppContext) -> Option<String> {
        let menus = cx.update(|cx| cx.get_menus()).unwrap_or_default();
        menus.iter().flat_map(|menu| menu.items.iter()).find_map(|item| match item {
            OwnedMenuItem::Action { name, action, .. } if action.partial_eq(&Quit) => Some(name.clone()),
            _ => None,
        })
    }

    fn english_ana() -> serde_json::Value {
        serde_json::json!({ "id": "u1", "username": "ana", "name": "Ana Ruiz", "locale": "en" })
    }

    fn sign_in_in_english(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let ana = serde_json::from_value(english_ana()).unwrap();
            crate::backend::Backend::core(cx).sign_in(ana, "access".into(), "refresh".into()).unwrap();
        });
    }

    /// Cambiar de idioma vuelve a poner el menú con los textos nuevos.
    ///
    /// Roturas que atrapa: no volver a poner el menú (queda en el idioma del
    /// arranque), o no mirar el idioma de la sesión.
    #[gpui_kit::test]
    fn the_menu_follows_the_language_on_macos(cx: &mut TestAppContext) {
        crate::testing::FakeServer::start().install(cx);
        cx.update(|cx| {
            install(Os::MacOs, &Labels::read(cx), cx);
            super::follow_language(Os::MacOs, cx);
        });
        let before = quit_name(cx).expect("el menú no tiene «Salir»");
        sign_in_in_english(cx);
        crate::testing::wait_until(cx, "el menú no cambió de idioma", |cx| quit_name(cx).is_some_and(|now| now != before));
        let english = cx.update(|cx| Labels::read(cx).quit);
        assert_eq!(quit_name(cx), Some(english));
    }

    /// Fuera de macOS cambiar de idioma no pone ningún menú.
    ///
    /// Rotura que atrapa: seguir el idioma también en Linux y Windows.
    #[gpui_kit::test]
    fn the_language_puts_no_menu_outside_macos(cx: &mut TestAppContext) {
        crate::testing::FakeServer::start().install(cx);
        cx.update(|cx| {
            install(Os::Linux, &Labels::read(cx), cx);
            super::follow_language(Os::Linux, cx);
        });
        sign_in_in_english(cx);
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.get_menus()).unwrap_or_default().is_empty());
    }

    /// `main.rs` registra la reapertura del Dock con la regla de arriba y abre
    /// la ventana principal.
    ///
    /// Roturas que atrapa: quitar el registro (el clic en el Dock no hace
    /// nada con la app viva y sin ventana), registrarlo sin la regla (una
    /// ventana de más por clic), o que lo que abre no sea el `Shell`.
    #[test]
    fn main_registers_the_dock_reopen_with_the_rule_and_the_shell() {
        let main = include_str!("main.rs");
        let body = main.split("application.on_reopen(").nth(1).expect("main.rs no registra on_reopen").split("});").next().unwrap();
        assert!(body.contains("app_menu::reopen_if_windowless(cx, app_menu::open_main_window)"), "{body}");
        let this_file = include_str!("app_menu.rs");
        let open = this_file.split("pub fn open_main_window(").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(open.contains("shell::Shell::new"));
    }

    /// Un enlace `cac://` con la app viva y sin ventana (macOS) reabre la
    /// principal **antes** de traerla al frente.
    ///
    /// Roturas que atrapa: no reabrir (el enlace se pierde sin ventana),
    /// reabrir después de traer al frente (nada que traer).
    #[test]
    fn a_link_from_outside_reopens_the_window_before_fronting_it() {
        let links = include_str!("links.rs");
        let body = links.split("pub(crate) fn open_from_outside(").nth(1).unwrap().split("\n}\n").next().unwrap();
        let reopen = body.find("crate::app_menu::reopen_if_windowless(cx, crate::app_menu::open_main_window)").expect("no reabre");
        let front = body.find("bring_to_front").expect("no trae al frente");
        assert!(reopen < front);
    }
}
