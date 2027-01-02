//! Cortar una corrida. Ansible y lo que instala un paquete van en su propio
//! grupo de procesos, así que un Ctrl-C de la terminal sólo llega a cac: aquí
//! se atiende, se termina cada grupo y no queda nada escrito.

use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static SIGNAL: AtomicI32 = AtomicI32::new(0);
static BUSY: AtomicUsize = AtomicUsize::new(0);

/// Lo que se le deja al hilo principal para contarle a cac que se cortó.
const REPORT: Duration = Duration::from_secs(10);

/// La señal que cortó, o 0.
pub fn signal() -> i32 {
    SIGNAL.load(Ordering::SeqCst)
}

/// Mientras viva, hay algo abierto en cac (una ejecución, una petición en
/// ensayo) que el hilo principal tiene que cerrar antes de salir.
pub struct Busy;

/// Para el hilo principal cuando hubo señal: la salida es de quien está
/// terminando los procesos, y sólo cuando acabe.
pub fn wait_for_exit() -> ! {
    loop {
        std::thread::park();
    }
}

pub fn busy() -> Busy {
    BUSY.fetch_add(1, Ordering::SeqCst);
    Busy
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Atiende Ctrl-C, SIGTERM y el cierre de la terminal. Sólo para los procesos
/// de línea de órdenes: la app cierra sus corridas al cerrar la ventana.
#[cfg(unix)]
pub fn watch() {
    use tokio::signal::unix::{signal as stream, SignalKind};
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        let (int, term, hup) = {
            // Registrados antes de volver: una señal inmediata ya se atiende.
            let _inside = rt.enter();
            let all = (stream(SignalKind::interrupt()), stream(SignalKind::terminate()), stream(SignalKind::hangup()));
            let (Ok(int), Ok(term), Ok(hup)) = all else { return };
            (int, term, hup)
        };
        std::thread::spawn(move || {
            let (mut int, mut term, mut hup) = (int, term, hup);
            let number = rt.block_on(async {
                tokio::select! {
                    _ = int.recv() => 2,
                    _ = term.recv() => 15,
                    _ = hup.recv() => 1,
                }
            });
            stop(number);
        });
    });
}

#[cfg(not(unix))]
pub fn watch() {}

#[cfg(unix)]
fn stop(number: i32) {
    SIGNAL.store(number, Ordering::SeqCst);
    // No vuelve hasta que todo lo lanzado ha muerto.
    crate::ansible::terminate_all();
    let start = Instant::now();
    while BUSY.load(Ordering::SeqCst) > 0 && start.elapsed() < REPORT {
        std::thread::sleep(Duration::from_millis(50));
    }
    crate::package::remove_own();
    std::process::exit(128 + number);
}
