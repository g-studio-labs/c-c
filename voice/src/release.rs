//! Soltar los dispositivos al colgar, y que entrar espere a que estén
//! sueltos.
//!
//! Colgar cuenta como hecho cuando el micrófono y el altavoz se han soltado,
//! no cuando se ha avisado a sus hilos. Y entrar justo después de colgar
//! (el core da la salida por hecha antes de que el motor termine) espera a
//! lo que aún se está soltando: si no, se abría el micrófono con el de la
//! llamada anterior todavía abierto, y Windows contestaba que estaba ocupado
//! (command-and-control-591). Las dos esperas tienen tope.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::capture::{release_all, ThreadGuard};

/// Lo que se está soltando de las llamadas que ya colgaron.
#[derive(Default)]
pub(crate) struct Releases {
    pending: AtomicUsize,
    settled: Notify,
}

/// Descuenta al soltarse: también si la tarea no llega a correr (el runtime
/// ya se estaba cerrando), y entonces nadie se queda esperando en vano.
struct Pending(Arc<Releases>);

impl Drop for Pending {
    fn drop(&mut self) {
        if self.0.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.settled.notify_waiters();
        }
    }
}

impl Releases {
    /// Suelta en un hilo de bloqueo, cada dispositivo con su tope, y lo
    /// cuenta como pendiente desde ya (antes de volver), para que quien entre
    /// a continuación lo vea.
    pub(crate) fn release(self: &Arc<Self>, handle: &Handle, guards: Vec<(&'static str, ThreadGuard)>, limit: Duration) -> Option<JoinHandle<()>> {
        if guards.is_empty() {
            return None;
        }
        self.pending.fetch_add(1, Ordering::SeqCst);
        let pending = Pending(self.clone());
        Some(handle.spawn_blocking(move || {
            release_all(guards, limit);
            drop(pending);
        }))
    }

    /// Espera a que no quede nada soltándose, como mucho `limit`. `false` si
    /// se acabó el tope.
    pub(crate) async fn settled(&self, limit: Duration) -> bool {
        let wait = async {
            loop {
                // Creado antes de mirar: un `notify_waiters` entre mirar y
                // esperar no se pierde.
                let notified = self.settled.notified();
                if self.pending.load(Ordering::SeqCst) == 0 {
                    return;
                }
                notified.await;
            }
        };
        tokio::time::timeout(limit, wait).await.is_ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::capture::guard_pair;
    use futures::FutureExt;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc;

    /// Un dispositivo de mentira: soltarlo espera a que la prueba abra la
    /// puerta, y cuenta cuántas veces se soltó.
    pub(crate) struct FakeDevice {
        gate: Option<mpsc::Receiver<()>>,
        released: Arc<AtomicU32>,
    }

    impl Drop for FakeDevice {
        fn drop(&mut self) {
            if let Some(gate) = self.gate.take() {
                let _ = gate.recv();
            }
            self.released.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Un hilo de audio de mentira con su guarda: como `capture::start_with`
    /// después de abrir. Devuelve la guarda y la puerta que deja soltarlo.
    pub(crate) fn fake_audio_thread(released: &Arc<AtomicU32>) -> (ThreadGuard, mpsc::Sender<()>) {
        let (guard, holder) = guard_pair();
        let (open, gate) = mpsc::channel();
        let device = FakeDevice { gate: Some(gate), released: released.clone() };
        std::thread::spawn(move || holder.hold(device));
        (guard, open)
    }

    const PLENTY: Duration = Duration::from_secs(30);

    /// `release` vuelve cuando el dispositivo está suelto, no antes, y con
    /// él atascado vuelve al tope diciendo que no lo soltó.
    ///
    /// Roturas que atrapa: volver sin esperar a que el hilo suelte el flujo
    /// (el colgar de antes de la 591); esperar sin tope a un controlador
    /// colgado; contar como suelto lo que no se soltó.
    #[test]
    fn releasing_waits_for_the_device_and_gives_up_at_its_limit() {
        let stuck_released = Arc::new(AtomicU32::new(0));
        let (stuck, gate) = fake_audio_thread(&stuck_released);
        assert!(!stuck.release(Duration::from_millis(100)), "dio por suelto un dispositivo que no se soltó");
        assert_eq!(stuck_released.load(Ordering::SeqCst), 0);
        gate.send(()).unwrap();

        let released = Arc::new(AtomicU32::new(0));
        let (guard, gate) = fake_audio_thread(&released);
        gate.send(()).unwrap();
        assert!(guard.release(PLENTY));
        // Medido justo al volver, sin esperar: `release` ya esperó.
        assert_eq!(released.load(Ordering::SeqCst), 1, "volvió antes de soltar el dispositivo");
    }

    /// Un hilo que acaba sin llegar a guardar nada (no abrió) cuenta como
    /// suelto al momento, y soltar la guarda sin `release` también suelta.
    ///
    /// Roturas que atrapa: quedarse esperando el tope entero por un
    /// micrófono que nunca se abrió; que soltar la guarda deje de avisar al
    /// hilo y el flujo se quede abierto para siempre.
    #[test]
    fn a_thread_that_never_held_anything_is_released_at_once_and_dropping_still_stops() {
        let (guard, holder) = guard_pair();
        drop(holder);
        assert!(guard.release(PLENTY));

        let released = Arc::new(AtomicU32::new(0));
        let (guard, gate) = fake_audio_thread(&released);
        gate.send(()).unwrap();
        let (watch, holder) = guard_pair();
        let counted = released.clone();
        // Un segundo hilo que espera al primero: termina cuando el primero
        // soltó su dispositivo.
        std::thread::spawn(move || {
            while counted.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            drop(holder);
        });
        drop(guard);
        assert!(watch.release(PLENTY), "soltar la guarda no paró el hilo");
        assert_eq!(released.load(Ordering::SeqCst), 1);
    }

    /// Colgar y volver a entrar: entrar espera a lo que se está soltando, y
    /// sólo a eso. Salir, cerrar y entrar no deja ningún flujo vivo.
    ///
    /// Roturas que atrapa: no contar lo que se suelta hasta que la tarea
    /// arranca (quien entra en ese hueco no espera); no avisar al acabar
    /// (entrar esperaría el tope entero); dar por asentado con algo todavía
    /// soltándose; descontar de más con dos colgares seguidos.
    #[test]
    fn joining_waits_for_what_the_last_call_is_still_releasing() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let releases = Arc::new(Releases::default());
        let released = Arc::new(AtomicU32::new(0));
        let (mic, mic_gate) = fake_audio_thread(&released);
        let (speaker, speaker_gate) = fake_audio_thread(&released);
        let (other_mic, other_gate) = fake_audio_thread(&released);

        let first = releases.release(runtime.handle(), vec![("micro", mic), ("altavoz", speaker)], PLENTY).unwrap();
        let second = releases.release(runtime.handle(), vec![("micro", other_mic)], PLENTY).unwrap();
        assert!(releases.release(runtime.handle(), Vec::new(), PLENTY).is_none(), "sin nada que soltar no hay nada que esperar");

        runtime.block_on(async {
            let mut join = Box::pin(releases.settled(PLENTY));
            assert!((&mut join).now_or_never().is_none(), "entró con los dispositivos de la llamada anterior abiertos");
            mic_gate.send(()).unwrap();
            speaker_gate.send(()).unwrap();
            first.await.unwrap();
            let mut still = Box::pin(releases.settled(PLENTY));
            assert!((&mut still).now_or_never().is_none(), "dio por asentado con otra llamada soltándose");
            other_gate.send(()).unwrap();
            second.await.unwrap();
            // Quienes ya esperaban se enteran al acabar, sin agotar el tope.
            assert!(join.await && still.await, "no avisó a quien esperaba: entrar esperó el tope entero");
        });
        assert_eq!(released.load(Ordering::SeqCst), 3, "quedó un flujo vivo");
    }

    /// Lo que no se suelta a tiempo no deja a nadie fuera para siempre:
    /// entrar espera su tope y sigue.
    ///
    /// Rotura que atrapa: una espera sin tope tras un controlador colgado.
    #[test]
    fn a_stuck_release_does_not_keep_anyone_out_forever() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let releases = Arc::new(Releases::default());
        let released = Arc::new(AtomicU32::new(0));
        let (mic, gate) = fake_audio_thread(&released);
        let _stuck = releases.release(runtime.handle(), vec![("micro", mic)], PLENTY).unwrap();
        assert!(!runtime.block_on(releases.settled(Duration::from_millis(1))));
        gate.send(()).unwrap();
    }
}
