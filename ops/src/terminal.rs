//! Terminales de verdad contra un servidor (`app/src-tauri/src/pty.rs`), para
//! la app nativa: aquí no hay xterm, así que además de la sesión vive su
//! pantalla (`vt100`), y quien pinta sólo lee filas de celdas.
//!
//! **Por SSH y no por el agente de a bordo**: la autorización ya existe y la
//! llave nunca sale del agente SSH del usuario. **Con un pty local y no con
//! tuberías**: sin tty, `ssh` no sabe el tamaño de la ventana y `htop` se
//! queda en 80×24 para siempre.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

use crate::ssh::{stage_public_key, EphemeralIdentity};

/// Las líneas que se guardan por encima de la pantalla: sin ellas, un
/// `docker logs` largo se pierde en cuanto termina de escribirse.
pub const SCROLLBACK: usize = 5000;

/// Dónde se abre la shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalTarget {
    /// La máquina: `ssh` a secas da la shell de login.
    Host,
    /// Dentro del contenedor de un servicio del swarm.
    Service(String),
}

/// A qué servidor se entra.
#[derive(Debug, Clone)]
pub struct SshServer {
    pub id: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// El guion que abre una shell dentro del contenedor de un servicio: `bash`
/// si la imagen lo trae y `sh` si no, y avisa cuando la tarea no corre en
/// esta máquina (`docker exec` sólo alcanza las de aquí).
pub fn service_shell_script(service: &str) -> Result<String, String> {
    if !valid_service_name(service) {
        return Err(format!("Refusing to open a shell for {service:?}: not a valid Docker service name."));
    }
    Ok(format!(
        r#"cid=$(docker ps -q -f label=com.docker.swarm.service.name={service} | head -n1)
if [ -z "$cid" ]; then
  echo "No task of {service} is running on this node — docker exec only reaches containers on the machine you log into."
  exit 1
fi
exec docker exec -it "$cid" sh -c 'command -v bash >/dev/null 2>&1 && exec bash || exec sh'"#
    ))
}

/// El nombre va dentro de un guion de shell: sólo lo que Docker acepta.
fn valid_service_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() && name.len() <= 128 => chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')),
        _ => false,
    }
}

/// Los argumentos de `ssh` para una sesión interactiva: `-tt` para que el
/// otro lado tenga tty, y que una conexión muerta se note en un minuto y
/// medio en vez de colgar la pestaña.
pub fn terminal_ssh_args(server: &SshServer, identity: Option<&str>, target: &TerminalTarget) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = ["-tt", "-p", &server.port.to_string(), "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new", "-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=3"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    if let Some(identity) = identity.filter(|identity| !identity.trim().is_empty()) {
        args.extend(["-i".into(), identity.trim().to_string(), "-o".into(), "IdentitiesOnly=yes".into()]);
    }
    // Sin `--`, un usuario o un host que empiece por `-` lo leía ssh como
    // una opción, y una opción así ejecuta lo que diga.
    args.push("--".into());
    args.push(format!("{}@{}", server.user, server.host));
    if let TerminalTarget::Service(name) = target {
        args.push(service_shell_script(name)?);
    }
    Ok(args)
}

/// Un color de celda, ya en RGB o como índice de la paleta de 256.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellColor {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl From<vt100::Color> for CellColor {
    fn from(color: vt100::Color) -> Self {
        match color {
            vt100::Color::Default => CellColor::Default,
            vt100::Color::Idx(index) => CellColor::Indexed(index),
            vt100::Color::Rgb(r, g, b) => CellColor::Rgb(r, g, b),
        }
    }
}

/// Un tramo de una fila con el mismo estilo: quien pinta pone uno por
/// estilo, no uno por celda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalRun {
    pub text: String,
    pub fg: CellColor,
    pub bg: CellColor,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// Lo que se ve: las filas, y dónde está el cursor si se ve.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TerminalScreen {
    pub rows: Vec<Vec<TerminalRun>>,
    pub cursor: Option<(u16, u16)>,
    /// Cuántas líneas por encima se está mirando (0: abajo del todo).
    pub scrolled: usize,
}

/// La pantalla de una sesión a partir de los bytes que llegan.
pub struct TerminalGrid {
    parser: vt100::Parser,
}

impl TerminalGrid {
    pub fn new(rows: u16, cols: u16) -> Self {
        TerminalGrid { parser: vt100::Parser::new(rows.max(1), cols.max(1), SCROLLBACK) }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.parser.screen_mut().set_size(rows.max(1), cols.max(1));
    }

    /// Sube o baja por lo guardado; `vt100` lo recorta a lo que hay.
    pub fn scroll(&mut self, lines: isize) {
        let now = self.parser.screen().scrollback() as isize;
        self.parser.screen_mut().set_scrollback((now + lines).max(0) as usize);
    }

    pub fn scroll_to_bottom(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    /// Si el programa del otro lado pidió el teclado de aplicación (las
    /// flechas de `vim` y `less` mandan otra cosa).
    pub fn application_cursor(&self) -> bool {
        self.parser.screen().application_cursor()
    }

    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    pub fn screen(&self) -> TerminalScreen {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let mut out = Vec::with_capacity(rows as usize);
        for row in 0..rows {
            let mut runs: Vec<TerminalRun> = Vec::new();
            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else { continue };
                // La segunda mitad de un carácter ancho no ocupa nada propio.
                if cell.is_wide_continuation() {
                    continue;
                }
                let (mut fg, mut bg) = (CellColor::from(cell.fgcolor()), CellColor::from(cell.bgcolor()));
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let contents = cell.contents();
                let text = if contents.is_empty() { " " } else { contents };
                match runs.last_mut() {
                    Some(last) if last.fg == fg && last.bg == bg && last.bold == cell.bold() && last.italic == cell.italic() && last.underline == cell.underline() => last.text.push_str(text),
                    _ => runs.push(TerminalRun { text: text.to_string(), fg, bg, bold: cell.bold(), italic: cell.italic(), underline: cell.underline() }),
                }
            }
            out.push(runs);
        }
        let cursor = (!screen.hide_cursor() && screen.scrollback() == 0).then(|| screen.cursor_position());
        TerminalScreen { rows: out, cursor, scrolled: screen.scrollback() }
    }
}

/// Una tecla, como la entrega la ventana (los nombres de GPUI: `enter`,
/// `up`, `f5`…).
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyPress<'a> {
    pub key: &'a str,
    pub key_char: Option<&'a str>,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd en macOS, Super en Linux: es de la app (copiar, pegar), no del
    /// terminal.
    pub platform: bool,
}

/// Los bytes que una tecla manda al otro lado, como xterm. `None`: la tecla
/// no es del terminal (Cmd-algo, o Ctrl-Shift-letra, que son copiar y pegar).
/// `application_cursor` es el modo que piden `vim` y `less`: sus flechas van
/// con `ESC O`, no con `ESC [`.
pub fn key_bytes(press: KeyPress, application_cursor: bool) -> Option<Vec<u8>> {
    if press.platform || (press.control && press.shift && press.key.len() == 1) {
        return None;
    }
    let cursor = |letter: char| if application_cursor { format!("\x1bO{letter}") } else { format!("\x1b[{letter}") };
    let named = match press.key {
        "enter" => Some("\r".to_string()),
        "backspace" => Some(if press.control { "\x08" } else { "\x7f" }.to_string()),
        "tab" if press.shift => Some("\x1b[Z".into()),
        "tab" => Some("\t".into()),
        "escape" => Some("\x1b".into()),
        "up" => Some(cursor('A')),
        "down" => Some(cursor('B')),
        "right" => Some(cursor('C')),
        "left" => Some(cursor('D')),
        "home" => Some(cursor('H')),
        "end" => Some(cursor('F')),
        "pageup" => Some("\x1b[5~".into()),
        "pagedown" => Some("\x1b[6~".into()),
        "delete" => Some("\x1b[3~".into()),
        "insert" => Some("\x1b[2~".into()),
        "f1" => Some("\x1bOP".into()),
        "f2" => Some("\x1bOQ".into()),
        "f3" => Some("\x1bOR".into()),
        "f4" => Some("\x1bOS".into()),
        "f5" => Some("\x1b[15~".into()),
        "f6" => Some("\x1b[17~".into()),
        "f7" => Some("\x1b[18~".into()),
        "f8" => Some("\x1b[19~".into()),
        "f9" => Some("\x1b[20~".into()),
        "f10" => Some("\x1b[21~".into()),
        "f11" => Some("\x1b[23~".into()),
        "f12" => Some("\x1b[24~".into()),
        _ => None,
    };
    if let Some(sequence) = named {
        let mut bytes = sequence.into_bytes();
        if press.alt && press.key != "escape" {
            bytes.insert(0, 0x1b);
        }
        return Some(bytes);
    }
    if press.control {
        let byte = match press.key {
            "space" | "@" | "2" => 0x00,
            "[" | "3" => 0x1b,
            "\\" | "4" => 0x1c,
            "]" | "5" => 0x1d,
            "6" => 0x1e,
            "-" | "/" | "7" => 0x1f,
            key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => key.as_bytes()[0].to_ascii_lowercase() - b'a' + 1,
            _ => return None,
        };
        return Some(if press.alt { vec![0x1b, byte] } else { vec![byte] });
    }
    let text = match press.key {
        "space" => " ",
        _ => press.key_char.filter(|text| !text.is_empty())?,
    };
    let mut bytes = text.as_bytes().to_vec();
    if press.alt {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}

/// Lo que se pega, envuelto si el programa lo pidió: así un pegado con
/// saltos de línea no se ejecuta línea a línea en la shell.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

/// Cómo acabó la sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEnd {
    Exited(u32),
}

struct Live {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

/// `cac_mcp::host::clean` for a program that goes to a pty: without the
/// AppImage variables the system `ssh` would load the image's libraries.
fn clean_pty(command: &mut CommandBuilder) {
    let env: Vec<(String, String)> = std::env::vars().collect();
    let (remove, path) = cac_mcp::host::appimage_cleanup(&env);
    for key in remove {
        command.env_remove(key);
    }
    if let Some(path) = path {
        command.env("PATH", path);
    }
}

/// Una sesión abierta. Cerrar es matar: soltarla sin cerrarla dejaría un
/// `ssh` vivo en la máquina, así que `Drop` también la mata.
pub struct TerminalSession {
    live: Arc<Mutex<Option<Live>>>,
    grid: Arc<Mutex<TerminalGrid>>,
    /// La clave pública vive lo que viva la sesión, no lo que la llamada que
    /// la abrió: `ssh` la vuelve a leer al reconectar.
    _identity: Option<EphemeralIdentity>,
}

impl TerminalSession {
    /// Abre `ssh` contra el servidor en un pty de `rows`×`cols`. `changed`
    /// se llama desde el hilo lector cada vez que la pantalla cambia, y
    /// `ended` una vez, al terminar.
    pub fn open_ssh(server: &SshServer, target: &TerminalTarget, rows: u16, cols: u16, changed: impl Fn() + Send + 'static, ended: impl FnOnce(TerminalEnd) + Send + 'static) -> Result<TerminalSession, String> {
        let staged = match crate::keychain::ssh_key(&server.id).ok().flatten().filter(|key| !key.trim().is_empty()) {
            Some(key) => Some(stage_public_key(&key)?),
            None => None,
        };
        let identity = staged.as_ref().map(|staged| staged.path.to_string_lossy().into_owned());
        let program = "ssh";
        let mut command = CommandBuilder::new(program);
        command.args(terminal_ssh_args(server, identity.as_deref(), target)?);
        if let Some(socket) = cac_mcp::ssh_agent::resolve_agent_socket() {
            command.env("SSH_AUTH_SOCK", socket);
        }
        let mut session = Self::spawn(command, rows, cols, changed, ended)?;
        session._identity = staged;
        Ok(session)
    }

    /// Lanza cualquier programa en un pty, con el entorno limpio de la
    /// AppImage. `open_ssh` lo usa; las pruebas, con un `sh` local.
    pub fn spawn(mut command: CommandBuilder, rows: u16, cols: u16, changed: impl Fn() + Send + 'static, ended: impl FnOnce(TerminalEnd) + Send + 'static) -> Result<TerminalSession, String> {
        clean_pty(&mut command);
        command.env("TERM", "xterm-256color");
        let size = PtySize { rows: rows.max(1), cols: cols.max(1), pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size).map_err(|e| format!("Could not open a terminal: {e}"))?;
        let child = pair.slave.spawn_command(command).map_err(|e| {
            let said = e.to_string();
            if said.contains("No such file") {
                "`ssh` binary not found on PATH.".to_string()
            } else {
                format!("Could not start ssh: {said}")
            }
        })?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| format!("Could not read from the terminal: {e}"))?;
        let writer = pair.master.take_writer().map_err(|e| format!("Could not write to the terminal: {e}"))?;
        let live = Arc::new(Mutex::new(Some(Live { master: pair.master, writer, child })));
        let grid = Arc::new(Mutex::new(TerminalGrid::new(rows, cols)));
        let (reading_live, reading_grid) = (live.clone(), grid.clone());
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if let Ok(mut grid) = reading_grid.lock() {
                            grid.feed(&buffer[..read]);
                        }
                        changed();
                    }
                }
            }
            let code = reading_live.lock().ok().and_then(|mut live| live.take()).and_then(|mut live| live.child.wait().ok()).map(|status| status.exit_code()).unwrap_or(0);
            ended(TerminalEnd::Exited(code));
        });
        Ok(TerminalSession { live, grid, _identity: None })
    }

    pub fn write(&self, bytes: &[u8]) -> Result<(), String> {
        let mut live = self.live.lock().map_err(|e| e.to_string())?;
        let live = live.as_mut().ok_or("That terminal session is gone")?;
        live.writer.write_all(bytes).and_then(|_| live.writer.flush()).map_err(|e| e.to_string())
    }

    /// El tamaño nuevo, al pty (que se lo dice a `ssh`, que manda SIGWINCH al
    /// otro lado) y a la pantalla.
    pub fn resize(&self, rows: u16, cols: u16) {
        if let Ok(mut grid) = self.grid.lock() {
            grid.resize(rows, cols);
        }
        if let Ok(live) = self.live.lock() {
            if let Some(live) = live.as_ref() {
                let _ = live.master.resize(PtySize { rows: rows.max(1), cols: cols.max(1), pixel_width: 0, pixel_height: 0 });
            }
        }
    }

    /// Lee la pantalla (o la mueve) sin sacarla de la sesión.
    pub fn with_grid<T>(&self, read: impl FnOnce(&mut TerminalGrid) -> T) -> Option<T> {
        self.grid.lock().ok().map(|mut grid| read(&mut grid))
    }

    pub fn close(&self) {
        if let Ok(mut live) = self.live.lock() {
            if let Some(mut live) = live.take() {
                let _ = live.child.kill();
            }
        }
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn the_service_script_finds_the_container_by_label_and_falls_back_to_sh() {
        let script = service_shell_script("portento_api").unwrap();
        assert!(script.contains("label=com.docker.swarm.service.name=portento_api"));
        assert!(script.contains("exec bash") && script.contains("exec sh"));
        assert!(script.contains("No task of portento_api is running on this node"));
    }

    /// Rotura que atrapa: dejar pasar al guion de shell un nombre que se
    /// escapa de la orden.
    #[test]
    fn a_name_that_could_escape_the_command_is_refused() {
        for bad in ["svc; rm -rf /", "svc$(id)", "svc`id`", "svc'x'", "svc\"x\"", "svc x", "svc|cat", "svc\nid", "-svc", ""] {
            assert!(service_shell_script(bad).is_err(), "{bad:?}");
        }
        assert!(service_shell_script(&"a".repeat(129)).is_err());
    }

    /// Rotura que atrapa: quitar el `--` (un host `-oProxyCommand=…` sería
    /// una opción) o el `-tt` (sin tty al otro lado no hay shell interactiva).
    #[test]
    fn ssh_gets_a_tty_a_pinned_key_and_the_target_after_the_double_dash() {
        let server = SshServer { id: "s".into(), host: "-oProxyCommand=x".into(), port: 2222, user: "root".into() };
        let args = terminal_ssh_args(&server, Some("/tmp/k.pub"), &TerminalTarget::Host).unwrap();
        assert_eq!(args[0], "-tt");
        assert!(args.windows(2).any(|pair| pair == ["-p", "2222"]));
        assert!(args.windows(2).any(|pair| pair == ["-i", "/tmp/k.pub"]));
        let dash = args.iter().position(|arg| arg == "--").unwrap();
        assert_eq!(args[dash + 1], "root@-oProxyCommand=x");
        assert_eq!(args.len(), dash + 2, "la máquina no lleva orden");
        let service = terminal_ssh_args(&server, None, &TerminalTarget::Service("api".into())).unwrap();
        assert!(!service.contains(&"-i".to_string()));
        assert!(service.last().unwrap().contains("service.name=api"));
        assert!(terminal_ssh_args(&server, None, &TerminalTarget::Service("a;b".into())).is_err());
    }

    fn keys(key: &str, key_char: Option<&str>) -> KeyPress<'static> {
        let leak = |text: &str| -> &'static str { Box::leak(text.to_string().into_boxed_str()) };
        KeyPress { key: leak(key), key_char: key_char.map(leak), ..Default::default() }
    }

    /// Roturas que atrapa: flechas con `ESC [` en modo aplicación (vim no se
    /// mueve), Ctrl-C que no manda 0x03, o tragarse Cmd-V y Ctrl-Shift-V, que
    /// son de la app.
    #[test]
    fn keys_become_what_xterm_sends() {
        assert_eq!(key_bytes(keys("a", Some("a")), false).unwrap(), b"a");
        assert_eq!(key_bytes(keys("ñ", Some("ñ")), false).unwrap(), "ñ".as_bytes());
        assert_eq!(key_bytes(keys("enter", None), false).unwrap(), b"\r");
        assert_eq!(key_bytes(keys("backspace", None), false).unwrap(), b"\x7f");
        assert_eq!(key_bytes(keys("space", Some(" ")), false).unwrap(), b" ");
        assert_eq!(key_bytes(keys("up", None), false).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes(keys("up", None), true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(keys("f5", None), false).unwrap(), b"\x1b[15~");
        assert_eq!(key_bytes(KeyPress { control: true, ..keys("c", Some("c")) }, false).unwrap(), [0x03]);
        assert_eq!(key_bytes(KeyPress { control: true, ..keys("[", None) }, false).unwrap(), [0x1b]);
        assert_eq!(key_bytes(KeyPress { alt: true, ..keys("b", Some("b")) }, false).unwrap(), b"\x1bb");
        assert_eq!(key_bytes(KeyPress { shift: true, ..keys("tab", None) }, false).unwrap(), b"\x1b[Z");
        assert!(key_bytes(KeyPress { platform: true, ..keys("v", Some("v")) }, false).is_none());
        assert!(key_bytes(KeyPress { control: true, shift: true, ..keys("v", Some("V")) }, false).is_none());
        assert!(key_bytes(keys("shift", None), false).is_none(), "una tecla sola de modificador no manda nada");
    }

    #[test]
    fn a_paste_is_bracketed_only_when_asked_and_newlines_become_returns() {
        assert_eq!(paste_bytes("a\nb", false), b"a\rb");
        assert_eq!(paste_bytes("a\r\nb", true), b"\x1b[200~a\rb\x1b[201~");
    }

    /// Rotura que atrapa: pintar crudo lo que no es texto (colores, mover el
    /// cursor) o perder el color de un tramo.
    #[test]
    fn the_grid_turns_escapes_into_styled_runs() {
        let mut grid = TerminalGrid::new(3, 20);
        grid.feed(b"ab\x1b[31mred\x1b[0m\r\n\x1b[1;44mX");
        let screen = grid.screen();
        let first = &screen.rows[0];
        assert_eq!(first[0].text, "ab");
        assert_eq!(first[1], TerminalRun { text: "red".into(), fg: CellColor::Indexed(1), bg: CellColor::Default, bold: false, italic: false, underline: false });
        assert_eq!(first.iter().map(|run| run.text.len()).sum::<usize>(), 20, "la fila entera, con su relleno");
        assert!(screen.rows[1][0].bold && screen.rows[1][0].bg == CellColor::Indexed(4));
        assert_eq!(screen.cursor, Some((1, 1)));
    }

    #[test]
    fn what_scrolls_off_can_be_read_back() {
        let mut grid = TerminalGrid::new(2, 10);
        grid.feed(b"one\r\ntwo\r\nthree\r\n");
        grid.scroll(5);
        let screen = grid.screen();
        assert_eq!(screen.rows[0][0].text.trim(), "one");
        assert!(screen.cursor.is_none(), "mirando atrás no se pinta el cursor");
        grid.scroll_to_bottom();
        assert_eq!(grid.screen().scrolled, 0);
    }

    /// De punta a punta con un `sh` local: lo que escribe llega a la
    /// pantalla, lo que se le manda le llega, y al salir se sabe con qué.
    #[test]
    #[cfg(unix)]
    fn a_real_pty_reaches_the_grid_and_reports_its_exit() {
        let (done_tx, done_rx) = mpsc::channel();
        let mut command = CommandBuilder::new("sh");
        command.args(["-c", "read line; echo got:$line; exit 3"]);
        let session = TerminalSession::spawn(command, 5, 40, || {}, move |end| done_tx.send(end).unwrap()).unwrap();
        session.write(b"hello\r").unwrap();
        let end = done_rx.recv_timeout(Duration::from_secs(20)).expect("la sesión terminó");
        assert_eq!(end, TerminalEnd::Exited(3));
        let text: String = session.with_grid(|grid| grid.screen()).unwrap().rows.iter().flatten().map(|run| run.text.clone()).collect();
        assert!(text.contains("got:hello"), "{text}");
        assert!(session.write(b"x").is_err(), "una sesión acabada no acepta más");
    }
}
