//! cac de escritorio, nativo, en GPUI.
//!
//! La ventana y sus pantallas. Sin lógica propia: toda regla vive en
//! `cac-core`, y aquí se pinta lo que el core diga.
//!
//! Con `CAC_SPIKE=1` abre la prueba de viabilidad de la Fase 0 en vez de la
//! app (command-and-control-374).

// En Windows, una app de ventana: sin esto cada arranque abre además una
// consola negra. Sólo en release, para que al desarrollar se siga viendo lo
// que la app escribe.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account;
mod create_org;
mod app_menu;
mod ask;
mod assets;
mod auth;
mod backend;
mod board;
mod brand;
mod calendar;
mod channel_tabs;
mod chat;
mod clipboard_image;
mod composer;
mod comms;
mod crash_log;
mod crash_report;
mod connect;
mod linked_pc;
mod decision_form;
mod devices;
mod decision_links;
mod diagrams;
mod doc_coverage;
mod doc_manage;
mod doc_points;
mod doc_review;
mod doc_share;
mod drop_wake;
mod docs;
mod docs_module;
mod editor;
mod editor_menu;
mod file_log;
mod files;
mod goals;
mod group_work;
mod groups;
#[cfg(test)]
mod groups_tests;
#[cfg(target_os = "macos")]
mod heic_macos;
mod identity;
mod inbox;
mod notice_prefs;
mod onepassword;
mod channel_dialog;
mod lang;
mod links;
mod log_view;
mod mentions;
mod message_actions;
mod mywork;
mod today;
mod audio_player;
mod pdf_preview;
mod picture_viewer;
mod requests;
mod search;
mod newtask;
mod notes;
mod notifier;
mod organization;
mod overview;
mod platform;
mod save_to_op;
mod system;
mod prompt;
mod reorder;
mod shell;
#[cfg(unix)]
mod single_instance;
mod sound;
mod spike;
mod task;
mod theme;
mod updater;
#[cfg(test)]
mod ui_rules;
mod thumbs;
mod voice;
mod voice_engine;
mod voice_chat;
mod voice_lobby;
mod voice_recording;
mod voice_report;
mod voice_ring;
mod voice_screen_picker;
mod voice_settings;
mod voice_video;
mod wall;
mod workspace;
mod zip_viewer;
#[cfg(test)]
mod testing;

use std::sync::Arc;

use cac_core::{Config, FileStorage};
use gpui_kit::*;

/// La variable con la que GPUI deja fijar la gráfica. El nombre es de Zed.
const GPUI_DEVICE_VAR: &str = "ZED_DEVICE_ID";
/// La de cac, para quien de verdad quiera fijarla en esta app.
const CAC_DEVICE_VAR: &str = "CAC_DEVICE_ID";

/// Qué gráfica se le pide a GPUI: la que diga `CAC_DEVICE_ID`, o ninguna.
///
/// Lo que haya en `ZED_DEVICE_ID` no cuenta: es un ajuste de otro programa.
/// En la máquina de jose estaba puesto para Zed (la Intel), la pantalla la
/// lleva la NVIDIA, y cac heredaba la Intel: al pegar texto salían manchas
/// (15-nov-2026, command-and-control-374). Sin fijar nada, GPUI elige bien.
fn device_to_ask_for(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    var(CAC_DEVICE_VAR).filter(|id| !id.trim().is_empty())
}

fn main() {
    // Humo del CI: enlazar no basta (`-ObjC` compila y revienta al arrancar), y
    // llegar hasta aquí demuestra que los inicializadores estáticos pasaron.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let mut logs_folder = None;
    // El diario, a su fichero (`file_log.rs`). Con `CAC_LOG=1` también a la
    // salida de errores, y todo desde `Info`: ante una ventana que se pinta
    // mal, lo primero es saber qué tarjeta y qué modo eligió GPUI.
    let echo = std::env::var_os("CAC_LOG").is_some();
    if let Some(dir) = system::logs_dir(system::Os::current(), |name| std::env::var(name).ok()) {
        file_log::FileLog::new(dir.clone(), echo).install();
        crash_log::install();
        logs_folder = Some(dir);
    }

    // Antes de arrancar GPUI y sin más hilos: es cuando se puede tocar el
    // entorno sin que nadie lo esté leyendo.
    match device_to_ask_for(|name| std::env::var(name).ok()) {
        Some(id) => std::env::set_var(GPUI_DEVICE_VAR, id),
        None => std::env::remove_var(GPUI_DEVICE_VAR),
    }

    // De quién viene este arranque, si es un relanzado tras actualizar. Se
    // quita del entorno para que no lo hereden los programas que lance.
    #[cfg(unix)]
    let replaced = single_instance::take_relaunch_mark(cac_mcp::desktop_update::RELAUNCH_OF_VAR);
    #[cfg(not(unix))]
    std::env::remove_var(cac_mcp::desktop_update::RELAUNCH_OF_VAR);

    let var = |name: &str| std::env::var(name).ok();
    let spike = std::env::var_os("CAC_SPIKE").is_some();
    let Some(data_dir) = system::data_dir(system::Os::current(), var) else {
        eprintln!("cac: esta máquina no dice dónde guardar los datos de su usuario");
        std::process::exit(1);
    };
    // El enlace con el que se lanzó (`cac-desktop cac://…`), si lo hay. Otro
    // argumento no es un enlace.
    let link = std::env::args().nth(1).and_then(|arg| links::launch_link(&arg));
    // Una sola app por persona: si ya hay una abierta, se le pasa el enlace
    // (o sólo «al frente») y ésta se cierra. Si el socket no se puede usar,
    // se arranca igual: mejor dos ventanas que ninguna.
    #[cfg(unix)]
    let instance = if spike {
        None
    } else {
        let dir = single_instance::socket_dir(var, &data_dir);
        let me = single_instance::my_uid();
        let message = single_instance::Message::for_launch(link.clone());
        match single_instance::claim_replacing(&dir, me, &message, replaced, single_instance::process_alive, single_instance::RELAUNCH_PATIENCE) {
            Ok(single_instance::Claim::Delivered) => std::process::exit(0),
            Ok(single_instance::Claim::First(listener)) => Some((listener, me)),
            Err(error) => {
                eprintln!("cac: sin instancia única ({error})");
                None
            }
        }
    };
    let server_url = system::server_url(var);
    let mut config = Config::new(server_url.clone());
    config.client = Some("desktop".to_string());
    config.device = Some(cac_core::Device {
        kind: "desktop".into(),
        name: system::device_name(),
        os: system::Os::current().wire_name().into(),
        version: env!("CARGO_PKG_VERSION").into(),
    });
    let system_language = system::system_language(system::Os::current(), var, system::preferred_languages);

    // El «abrir URL» del sistema (macOS lo manda así, no en los argumentos,
    // también a la app ya abierta). Llega sin contexto: va por un canal al
    // mismo camino que lo que entrega otra instancia.
    let (opened_urls, mut urls_to_open) = tokio::sync::mpsc::unbounded_channel::<String>();
    // Un solo motor de voz para toda la app. Lo que puede publicar se mide en
    // su propio hilo mientras arranca GPUI (`Measuring`): en Windows es crear
    // un capturador de pantalla, y no en el hilo de la interfaz. Después de
    // tocar el entorno, porque medir lo lee (Wayland o X11).
    let engine = cac_voice::Engine::new();
    let measuring = {
        let engine = engine.clone();
        voice_engine::Measuring::start(move || {
            let can = engine.capabilities();
            log::info!(
                "cac-desktop v{} en {} {}; voz: con motor (cámara: {}, pantalla: {})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                if can.camera { "sí" } else { "no" },
                match can.screen {
                    Some(cac_voice::ScreenChooser::App) => "sí, la app elige",
                    Some(cac_voice::ScreenChooser::System) => "sí, elige el sistema",
                    Some(cac_voice::ScreenChooser::Main) => "sí, la pantalla principal",
                    None => "no",
                }
            );
            can
        })
    };

    let application = gpui_kit::application().with_assets(assets::Assets);
    application.on_open_urls(move |urls| {
        for link in urls.iter().filter_map(|url| links::launch_link(url)) {
            let _ = opened_urls.send(link);
        }
    });
    application.on_reopen(|cx| {
        app_menu::reopen_if_windowless(cx, app_menu::open_main_window);
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        // Las confirmaciones, donde el sistema no tiene diálogo propio (Linux).
        prompt::install(cx);
        // Antes de abrir ninguna ventana: es con lo que Windows agrupa la app
        // en la barra y con lo que el sistema firma sus avisos.
        cx.set_app_identity(identity::APP_ID, identity::APP_NAME);
        cx.set_global(lang::SystemLanguage(system_language));
        if let Err(error) = backend::Backend::install(config, Arc::new(FileStorage::new(data_dir)), cx) {
            eprintln!("cac: no se pudo arrancar: {error}");
            std::process::exit(1);
        }
        sound::install(Arc::new(sound::Speaker::new()), cx);
        // Without `op` there is no global, and the sign-in screen offers nothing.
        if let Some(found) = onepassword::OnePassword::find(system::Os::current(), std::env::var_os("PATH"), &server_url) {
            cx.set_global(found);
        }
        if let Some(dir) = logs_folder.clone() {
            cx.set_global(file_log::LogsFolder(dir));
        }
        // Los diagramas mermaid ya dibujados se guardan en la caché del
        // sistema: se ven sin red y no se vuelven a dibujar.
        diagrams::Diagrams::install(system::cache_dir(system::Os::current(), var), cx);
        // La voz, en los tres sistemas; la cámara y la pantalla, sólo donde el
        // motor las publica.
        {
            let core = backend::Backend::core(cx);
            let live = Arc::new(voice_engine::LiveVoice::new(core.clone(), engine));
            cx.set_global(voice_engine::Devices(live.engine()));
            measuring.install(cx);
            cx.set_global(voice_video::VideoFeeds(live.clone()));
            let voice = live.clone();
            voice_engine::hang_up_on_exit(std::rc::Rc::new(move || voice.hang_up_now(voice_engine::EXIT_HANG_UP)), cx);
            core.set_voice_engine(live);
            voice_settings::restore_choices(cx);
        }
        theme::apply_preference(cx);
        cx.spawn(async move |cx| {
            while let Some(link) = urls_to_open.recv().await {
                cx.update(|cx| links::open_from_outside(link, cx));
            }
        })
        .detach();
        // Lo que llega de otra instancia: la ventana al frente, y su enlace.
        #[cfg(unix)]
        if let Some((listener, me)) = instance {
            let (sender, mut arrived) = tokio::sync::mpsc::unbounded_channel();
            single_instance::serve(listener, me, move |message| {
                let _ = sender.send(message);
            });
            cx.spawn(async move |cx| {
                while let Some(message) = arrived.recv().await {
                    cx.update(|cx| links::from_another_launch(message, cx));
                }
            })
            .detach();
        }
        // Cmd+Q (Ctrl+Q fuera de macOS) y el menú de la app.
        let menu_labels = app_menu::Labels::read(cx);
        app_menu::install(system::Os::current(), &menu_labels, cx);
        app_menu::follow_language(system::Os::current(), cx);
        // Nada sigue tocando un servidor sin nadie mirando.
        cx.on_app_quit(|_| {
            platform::provision_engine::stop_all();
            async {}
        })
        .detach();
        // Para «Conectar Claude Code»: dónde está `cac-mcp` en esta máquina y
        // de dónde se baja. Lo decide el MCP (`cac_mcp::update`).
        cx.set_global(connect::McpSetup {
            machine: cac_mcp::update::Machine::from_env(),
            server_url: server_url.clone(),
            claude: std::sync::Arc::new(cac_mcp::claude_code::SystemClaude),
        });

        // El aviso de versión nueva (`updater.rs`): una vez al arrancar y una
        // al día. Sin `CAC_DESKTOP_NO_UPDATE_CHECK`, y nada se instala solo.
        if !cac_mcp::desktop_update::Updater::checks_disabled() {
            cx.set_global(updater::UpdateSetup(cac_mcp::desktop_update::Updater::from_env(env!("CARGO_PKG_VERSION"))));
        }

        let options = identity::main_window_options(cx);
        if spike {
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| spike::Spike::new(window, cx)))
                .expect("no se pudo abrir la ventana");
        } else {
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| shell::Shell::new(window, cx)))
                .expect("no se pudo abrir la ventana");
            if let Some(link) = link {
                links::open_from_outside(link, cx);
            }
        }
    });
    // Con el bucle acabado ya se colgó y se soltó todo (`hang_up_on_exit`).
    // Lo que queda es soltar la `App`, y con ella el runtime del core, que
    // espera **sin tope** a sus tareas de bloqueo: un proceso que se queda
    // ahí sigue vivo, sin ventana, con lo que tuviera abierto
    // (command-and-control-591). No hay nada más que guardar.
    log::logger().flush();
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::{device_to_ask_for, CAC_DEVICE_VAR, GPUI_DEVICE_VAR};

    /// La gráfica que fijó otro programa no se hereda.
    ///
    /// Rotura que atrapa: volver a hacer caso de `ZED_DEVICE_ID`, que en la
    /// máquina de jose ponía a cac a pintar con la gráfica que no lleva la
    /// pantalla.
    #[test]
    fn another_programs_gpu_choice_is_not_inherited() {
        let only_zed = |name: &str| (name == GPUI_DEVICE_VAR).then(|| "9a68".to_string());
        assert_eq!(device_to_ask_for(only_zed), None);
    }

    /// Quien quiera fijarla en cac, puede, con la variable de cac.
    ///
    /// Rotura que atrapa: que la app no deje elegir gráfica de ninguna manera.
    #[test]
    fn cac_has_its_own_way_to_pin_the_gpu() {
        let both = |name: &str| match name {
            n if n == CAC_DEVICE_VAR => Some("25a2".to_string()),
            n if n == GPUI_DEVICE_VAR => Some("9a68".to_string()),
            _ => None,
        };
        assert_eq!(device_to_ask_for(both).as_deref(), Some("25a2"));
        let blank = |name: &str| (name == CAC_DEVICE_VAR).then(|| "  ".to_string());
        assert_eq!(device_to_ask_for(blank), None);
    }
}
