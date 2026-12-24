//! The one thread that runs Bukkit code.
//!
//! Bukkit plugins expect a main thread, and Java code needs a larger stack than the server's
//! worker threads have. Every call into the layer therefore runs here, and its callers await the
//! result.

use std::{
    cell::RefCell,
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    task::{Context, Poll, Wake, Waker},
};

use tokio::sync::oneshot;

/// Plugins recurse deeply (world edits, configuration trees).
pub const STACK_SIZE: usize = 16 * 1024 * 1024;

enum Message {
    Job(Box<dyn FnOnce() + Send>),
    /// A future [`wait`] polls may go on.
    Wake,
}

thread_local! {
    /// The queue, on the plugin thread only.
    static QUEUE: RefCell<Option<Queue>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct Queue {
    sender: Sender<Message>,
    receiver: Rc<Receiver<Message>>,
}

fn queue() -> Option<Queue> {
    QUEUE.with_borrow(Clone::clone)
}

/// Whether the calling thread is the plugin thread.
pub fn is_current() -> bool {
    QUEUE.with_borrow(Option::is_some)
}

/// Hands jobs to the plugin thread. The thread stays until the process ends, as the JVM does.
#[derive(Clone)]
pub struct MainThread {
    sender: Sender<Message>,
}

impl MainThread {
    pub fn spawn(runtime: tokio::runtime::Handle) -> std::io::Result<Self> {
        let (sender, receiver) = channel();
        let wakes = sender.clone();
        std::thread::Builder::new()
            .name("Bukkit-Main".into())
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let _runtime = runtime.enter();
                let receiver = Rc::new(receiver);
                QUEUE.set(Some(Queue {
                    sender: wakes,
                    receiver: receiver.clone(),
                }));
                while let Ok(message) = receiver.recv() {
                    if let Message::Job(job) = message {
                        run_job(job);
                    }
                }
            })?;
        Ok(Self { sender })
    }

    /// Runs `job` on the plugin thread; at once when this is it, for events a plugin's own call
    /// caused. `None` when the thread is gone or the job panicked.
    pub async fn run<R: Send + 'static>(
        &self,
        job: impl FnOnce() -> R + Send + 'static,
    ) -> Option<R> {
        if is_current() {
            return Some(job());
        }
        let (done, result) = oneshot::channel();
        self.sender
            .send(Message::Job(Box::new(move || {
                let _ = done.send(job());
            })))
            .ok()?;
        result.await.ok()
    }
}

/// A panic ends only the job: the thread has to serve the rest.
pub fn run_job(job: Box<dyn FnOnce() + Send>) {
    if catch_unwind(AssertUnwindSafe(job)).is_err() {
        tracing::error!("A call into the Bukkit layer panicked");
    }
}

struct QueueWaker {
    woken: AtomicBool,
    sender: Sender<Message>,
}

impl Wake for QueueWaker {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::Release);
        let _ = self.sender.send(Message::Wake);
    }
}

/// Waits for `future`. On the plugin thread, jobs of other threads run meanwhile: the future may
/// depend on one, such as a chunk load whose event waits for this thread.
pub fn wait<F: Future>(future: F) -> F::Output {
    let Some(Queue { sender, receiver }) = queue() else {
        return tokio::runtime::Handle::current().block_on(future);
    };
    let waker = Arc::new(QueueWaker {
        woken: AtomicBool::new(true),
        sender,
    });
    let task = Waker::from(waker.clone());
    let mut context = Context::from_waker(&task);
    let mut future = pin!(future);
    loop {
        // A job below may wait too and take this future's `Wake`: the flag still tells
        if waker.woken.swap(false, Ordering::AcqRel) {
            if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return output;
            }
            continue;
        }
        if let Ok(Message::Job(job)) = receiver.recv() {
            run_job(job);
        }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, clippy::panic, reason = "a test may panic")]
mod tests {
    use super::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .build()
            .unwrap()
    }

    #[test]
    fn a_job_of_the_plugin_thread_runs_at_once() {
        let runtime = runtime();
        let main = MainThread::spawn(runtime.handle().clone()).unwrap();
        let nested = main.clone();
        let result = runtime.block_on(main.run(move || {
            let mut run = pin!(nested.run(|| 7));
            let mut context = Context::from_waker(Waker::noop());
            matches!(run.as_mut().poll(&mut context), Poll::Ready(Some(7)))
        }));
        assert_eq!(result, Some(true));
    }

    #[test]
    fn a_panicking_job_does_not_end_the_thread() {
        let runtime = runtime();
        let main = MainThread::spawn(runtime.handle().clone()).unwrap();
        let failed: Option<()> = runtime.block_on(main.run(|| panic!("job")));
        assert_eq!(failed, None);
        assert_eq!(runtime.block_on(main.run(|| 1)), Some(1));
    }

    #[test]
    fn waiting_serves_the_jobs_the_future_depends_on() {
        let runtime = runtime();
        let main = MainThread::spawn(runtime.handle().clone()).unwrap();
        let inner = main.clone();
        let (outer_done, outer) = oneshot::channel::<u32>();
        let result = runtime.block_on(main.run(move || {
            wait(async {
                // Runs on a worker, whose job in turn waits on the plugin thread
                let job = inner.clone();
                let value = tokio::spawn(async move {
                    job.run(|| {
                        wait(async {
                            tokio::spawn(async move { outer_done.send(3) })
                                .await
                                .unwrap()
                        })
                        .unwrap();
                        4
                    })
                    .await
                });
                value.await.unwrap().unwrap() + outer.await.unwrap()
            })
        }));
        assert_eq!(result, Some(7));
    }
}
