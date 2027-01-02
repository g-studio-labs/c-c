//! The one door to spawning, waiting and reading a clock.
//!
//! On native this is tokio and std, untouched. In a browser there is no
//! runtime and no monotonic clock in std: `tokio::spawn`, `tokio::time` and
//! `std::time::Instant::now` all compile for wasm and panic when called, so
//! nothing but a run in a browser would tell. Everything in the core goes
//! through here instead.
//! Guard: `rt::tests::the_core_only_reaches_the_runtime_through_here`.

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::*;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    pub(crate) use std::time::Instant;
    /// The clock the timers run on. In tests it can be paused, std's cannot.
    pub(crate) use tokio::time::Instant as TimerInstant;

    pub(crate) use tokio::spawn;
    pub(crate) use tokio::task::JoinSet;
    pub(crate) use tokio::time::{sleep, sleep_until, timeout};

    #[cfg(feature = "servers")]
    pub(crate) use tokio::task::{spawn_blocking, AbortHandle, JoinError};
    #[cfg(feature = "servers")]
    pub(crate) use tokio::time::timeout_at;

    /// Whether `spawn` would work here: a caller outside a runtime (a window
    /// closing, a phone's main thread) would panic.
    pub(crate) fn can_spawn() -> bool {
        tokio::runtime::Handle::try_current().is_ok()
    }

    /// Runs `work` after `wait`, from wherever it is asked: without a runtime,
    /// on a thread of its own.
    pub(crate) fn later(wait: std::time::Duration, work: impl FnOnce() + Send + 'static) {
        if can_spawn() {
            spawn(async move {
                sleep(wait).await;
                work();
            });
        } else {
            std::thread::spawn(move || {
                std::thread::sleep(wait);
                work();
            });
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::{Cell, RefCell};
    use std::future::{poll_fn, Future};
    use std::pin::{pin, Pin};
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use wasm_bindgen::prelude::*;

    /// Runs `work` after `wait`.
    pub(crate) fn later(wait: Duration, work: impl FnOnce() + 'static) {
        spawn(async move {
            sleep(wait).await;
            work();
        });
    }

    pub(crate) use web_time::Instant;

    #[wasm_bindgen]
    extern "C" {
        // Globals, not methods of `window`: a worker has them too.
        #[wasm_bindgen(js_name = setTimeout)]
        fn set_timeout(handler: &js_sys::Function, millis: i32) -> JsValue;
        #[wasm_bindgen(js_name = clearTimeout)]
        fn clear_timeout(id: &JsValue);
    }

    /// The task never delivered: it was dropped before finishing.
    #[derive(Debug)]
    pub(crate) struct JoinError;

    #[derive(Debug)]
    pub(crate) struct Elapsed;

    /// Like tokio's: dropping it lets the task go on by itself.
    pub(crate) struct JoinHandle<T>(tokio::sync::oneshot::Receiver<T>);

    impl<T> Future for JoinHandle<T> {
        type Output = Result<T, JoinError>;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            Pin::new(&mut self.0).poll(cx).map_err(|_| JoinError)
        }
    }

    pub(crate) fn spawn<F>(task: F) -> JoinHandle<F::Output>
    where
        F: Future + 'static,
    {
        let (done, handle) = tokio::sync::oneshot::channel();
        wasm_bindgen_futures::spawn_local(async move {
            let _ = done.send(task.await);
        });
        JoinHandle(handle)
    }

    pub(crate) fn can_spawn() -> bool {
        true
    }

    struct Timer {
        id: JsValue,
        fired: Rc<Cell<bool>>,
        waker: Rc<RefCell<Option<Waker>>>,
        _handler: Closure<dyn FnMut()>,
    }

    impl Timer {
        fn new(millis: i32) -> Self {
            let fired = Rc::new(Cell::new(false));
            let waker: Rc<RefCell<Option<Waker>>> = Rc::default();
            let handler = Closure::<dyn FnMut()>::new({
                let (fired, waker) = (fired.clone(), waker.clone());
                move || {
                    fired.set(true);
                    let waiting = waker.borrow_mut().take();
                    if let Some(waiting) = waiting {
                        waiting.wake();
                    }
                }
            });
            let id = set_timeout(handler.as_ref().unchecked_ref(), millis);
            Self { id, fired, waker, _handler: handler }
        }
    }

    impl Future for Timer {
        type Output = ();
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.fired.get() {
                return Poll::Ready(());
            }
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }

    impl Drop for Timer {
        fn drop(&mut self) {
            clear_timeout(&self.id);
        }
    }

    pub(crate) async fn sleep(duration: Duration) {
        let mut left = duration.as_millis();
        loop {
            // `setTimeout` keeps its delay in an i32: anything longer (a
            // meeting next month) would fire at once.
            let step = left.min(i32::MAX as u128);
            Timer::new(step as i32).await;
            left -= step;
            if left == 0 {
                return;
            }
        }
    }

    pub(crate) async fn timeout<F: Future>(duration: Duration, future: F) -> Result<F::Output, Elapsed> {
        let mut future = pin!(future);
        let mut deadline = pin!(sleep(duration));
        poll_fn(|cx| {
            if let Poll::Ready(output) = future.as_mut().poll(cx) {
                return Poll::Ready(Ok(output));
            }
            deadline.as_mut().poll(cx).map(|()| Err(Elapsed))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }

    /// The code that ships: no comments, and without the items under
    /// `#[cfg(test)]`, which only ever run on native.
    fn shipped(source: &str) -> String {
        let mut out = String::new();
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            if line.trim() == "#[cfg(test)]" {
                let indent = &line[..line.len() - line.trim_start().len()];
                let (close, close_call) = (format!("{indent}}}"), format!("{indent}}};"));
                // The item ends where its brace closes at the same indent, or
                // right away if it fits in one line.
                for (at, inner) in lines.by_ref().enumerate() {
                    let one_line = at == 0 && (inner.ends_with(';') || inner.ends_with('}'));
                    if one_line || inner == close || inner == close_call {
                        break;
                    }
                }
                continue;
            }
            if !line.trim_start().starts_with("//") {
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

    /// What reaches the runtime or the clock without going through `rt`.
    ///
    /// For tokio it lists what is allowed, not what is not: a new corner of
    /// tokio is refused until someone checks that it works in a browser.
    fn direct_uses(source: &str) -> Vec<String> {
        const ALLOWED: [&str; 4] = ["sync::", "join!", "select!", "pin!"];
        let code = shipped(source);
        let mut found = Vec::new();
        for line in code.lines() {
            let runtime = line.match_indices("tokio::").any(|(at, name)| {
                let rest = &line[at + name.len()..];
                !ALLOWED.iter().any(|allowed| rest.starts_with(allowed))
            });
            let clock = line.contains("std::time::") && (line.contains("Instant") || line.contains("SystemTime"));
            if runtime || clock || line.contains("std::thread") {
                found.push(line.trim().to_string());
            }
        }
        found
    }

    /// Breakage it catches: a `tokio::spawn`, a `tokio::time::sleep` or an
    /// `Instant::now` of std written straight in the core. It compiles for
    /// wasm and panics in the browser.
    #[test]
    fn the_core_only_reaches_the_runtime_through_here() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        assert!(files.len() > 80, "the scan found too few files: {}", files.len());
        let mut offending = Vec::new();
        for file in files {
            let name = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            // This file is the door, and the loopback is sockets: it does not
            // exist in a browser.
            if name == "rt.rs" {
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap();
            offending.extend(
                direct_uses(&source)
                    .into_iter()
                    .filter(|line| !(name == "browser_sign_in.rs" && (line.starts_with("use tokio::io::") || line.starts_with("use tokio::net::"))))
                    .map(|line| format!("{name}: {line}")),
            );
        }
        assert!(offending.is_empty(), "use crate::rt instead:\n{}", offending.join("\n"));
    }

    /// Without this, a scan that sees nothing would pass forever.
    #[test]
    fn the_scan_sees_direct_uses_and_skips_tests_and_comments() {
        let source = "use std::time::{Duration, Instant};\n// tokio::spawn(x)\nlet a: tokio::sync::Mutex<()>;\n\
                      tokio::join!(a, b);\ntokio::spawn(x);\nrt::spawn(tokio::time::sleep(d));\n\
                      #[cfg(test)]\nmod tests {\n    fn f() {\n        tokio::spawn(x);\n    }\n}\nuse std::time::SystemTime;\n\
                      use tokio::{time, task};\n";
        assert_eq!(
            direct_uses(source),
            [
                "use std::time::{Duration, Instant};",
                "tokio::spawn(x);",
                "rt::spawn(tokio::time::sleep(d));",
                "use std::time::SystemTime;",
                "use tokio::{time, task};",
            ]
        );
    }
}
