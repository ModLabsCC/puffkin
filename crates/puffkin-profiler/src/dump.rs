//! What every thread does at one moment, to find out why a server hangs.

use std::fmt::Write as _;

use crate::sampler::Sampler;
use crate::symbols::Symbols;

#[derive(Debug)]
pub struct ThreadDump {
    pub name: String,
    /// The world and the part of the tick that the thread works for.
    pub work: Option<String>,
    /// The thread is blocked in the operating system instead of running.
    pub waiting: bool,
    /// The running functions, innermost first.
    pub functions: Vec<String>,
}

/// Reads the stacks of all other threads. Those that do the tick's work come first, and of them
/// those that run. Empty on systems without thread sampling.
#[must_use]
pub fn threads() -> Vec<ThreadDump> {
    let Some(mut sampler) = Sampler::new() else {
        return Vec::new();
    };
    let mut stacks = Vec::new();
    sampler.dump(|thread, stack| {
        let frames = stack.frames.to_vec();
        stacks.push((thread.name.to_owned(), thread.tag, stack.waiting, frames));
    });
    stacks.sort_by_key(|(_, tag, waiting, _)| (tag.is_none(), *waiting));

    let mut symbols = Symbols::default();
    let mut threads = Vec::new();
    for (name, tag, waiting, frames) in stacks {
        let mut functions = Vec::new();
        for address in frames {
            let names = symbols.resolve(address).iter();
            functions.extend(names.map(|function| function.name.clone()));
        }
        threads.push(ThreadDump {
            name,
            work: (!tag.is_none())
                .then(|| format!("{} / {}", tag.world().name(), tag.phase().name())),
            waiting,
            functions,
        });
    }
    threads
}

/// Lists the threads with their functions. Threads that do the same share an entry.
#[must_use]
pub fn describe(threads: &[ThreadDump]) -> String {
    let mut groups: Vec<(String, &[String])> = Vec::new();
    for thread in threads {
        let mut title = thread.name.clone();
        // Writing to a string cannot fail.
        if let Some(work) = &thread.work {
            let _ = write!(title, " [{work}]");
        }
        if thread.waiting {
            title.push_str(" (waiting)");
        }
        match groups
            .iter_mut()
            .find(|(_, functions)| *functions == thread.functions)
        {
            Some((titles, _)) => {
                let _ = write!(titles, ", {title}");
            }
            None => groups.push((title, &thread.functions)),
        }
    }
    let mut text = String::new();
    for (titles, functions) in groups {
        let _ = writeln!(text, "{titles}:");
        for function in functions {
            let _ = writeln!(text, "    {function}");
        }
        text.push('\n');
    }
    text
}

#[cfg(all(test, any(target_os = "linux", all(windows, target_arch = "x86_64"))))]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::capture::tests::CAPTURES;
    use crate::scope::{Phase, Tag, WorldId};

    #[inline(never)]
    fn never_ends(stop: &AtomicBool) {
        while !stop.load(Relaxed) {
            std::hint::spin_loop();
        }
    }

    #[inline(never)]
    fn waits_for_a_lock(lock: &Mutex<()>) {
        drop(lock.lock().unwrap());
    }

    fn blames_the_loop(threads: &[ThreadDump]) -> bool {
        let does = |index: usize, name: &str, function: &str| {
            threads.get(index).is_some_and(|thread| {
                thread.name == name
                    && thread.work.as_deref() == Some("dump test / entities")
                    && thread.waiting == (name == "Waits")
                    && thread.functions.iter().any(|it| it.ends_with(function))
            })
        };
        let mut unrelated = threads.iter().filter(|it| it.name == "Unrelated");
        does(0, "Loops", "never_ends")
            && does(1, "Waits", "waits_for_a_lock")
            && unrelated.any(|it| it.work.is_none())
            && describe(threads).starts_with("Loops [dump test / entities]:\n")
    }

    #[test]
    fn the_thread_that_holds_up_the_tick_comes_first() {
        const DEADLINE: Duration = Duration::from_secs(20);
        let _guard = CAPTURES.lock().unwrap_or_else(PoisonError::into_inner);
        let tag = Tag::new(WorldId::register("dump test"), Phase::Entities);
        let stop = AtomicBool::new(false);
        let lock = Mutex::new(());
        let held = lock.lock().unwrap();
        let threads = std::thread::scope(|scope| {
            let thread = |name: &str| std::thread::Builder::new().name(name.into());
            let waits = || {
                let _scope = tag.enter();
                waits_for_a_lock(&lock);
            };
            let loops = || {
                let _scope = tag.enter();
                never_ends(&stop);
            };
            thread("Waits").spawn_scoped(scope, waits).unwrap();
            thread("Loops").spawn_scoped(scope, loops).unwrap();
            thread("Unrelated")
                .spawn_scoped(scope, || never_ends(&stop))
                .unwrap();
            let started = Instant::now();
            let mut threads = threads();
            // On a busy computer a thread can get no processor time to show its stack.
            while !blames_the_loop(&threads) && started.elapsed() < DEADLINE {
                threads = super::threads();
            }
            stop.store(true, Relaxed);
            drop(held);
            threads
        });

        assert!(blames_the_loop(&threads), "{threads:?}");
    }
}
