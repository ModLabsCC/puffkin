//! Tells a guest call that keeps the server busy from one that only waits for something outside it.

use std::{
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use tokio::sync::watch;

use crate::chain::{ChainHold, RootAdmissionGuard, current_activity, polled_guest};

/// What a guest call waits for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Waiting {
    /// Its guest runs, or the server works for it.
    No,
    /// Something outside the server, such as an answer from another one.
    Outside,
    /// Another guest call, which waits for something outside the server.
    OtherGuest,
}

/// A guest call, or the server's work for one of its imports.
///
/// They form a tree: an import belongs to the call that made it, and a call that import caused
/// belongs to the import. Once nothing in the tree is busy, only something outside the server can
/// continue it, so the call at its root gives up its admission.
pub struct Activity {
    kind: Kind,
    parent: Option<Arc<Self>>,
    /// Locked before the state of the parent, never after it.
    state: Mutex<State>,
}

enum Kind {
    Call {
        /// The admission this call took, unless it joined a chain.
        chain: Option<Weak<ChainHold>>,
        waiting: watch::Sender<Waiting>,
    },
    Import,
}

#[derive(Default)]
struct State {
    /// Whether a call awaits its guest, rather than running host code of its own.
    in_guest: bool,
    /// Whether that guest has nothing to run until one of its imports is done.
    guest_waits: bool,
    children: usize,
    busy_children: usize,
    ended: bool,
}

impl Activity {
    fn start(kind: Kind, parent: Option<Arc<Self>>) -> Arc<Self> {
        if let Some(parent) = &parent {
            parent.update(|state| {
                state.children += 1;
                state.busy_children += 1;
            });
        }
        Arc::new(Self {
            kind,
            parent,
            state: Mutex::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    const fn is_busy(&self, state: &State) -> bool {
        let works = match self.kind {
            Kind::Call { .. } => !state.guest_waits,
            Kind::Import => state.children == 0,
        };
        works || state.busy_children > 0
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        let was_busy = self.is_busy(&state);
        change(&mut state);
        let is_busy = self.is_busy(&state);
        if is_busy == was_busy || state.ended {
            return;
        }
        if let Kind::Call { chain, waiting } = &self.kind {
            waiting.send_replace(match (is_busy, state.children) {
                (true, _) => Waiting::No,
                (false, 0) => Waiting::Outside,
                (false, _) => Waiting::OtherGuest,
            });
            if !is_busy && let Some(chain) = chain.as_ref().and_then(Weak::upgrade) {
                chain.revoke();
            }
        }
        if let Some(parent) = &self.parent {
            parent.child_changed(is_busy);
        }
    }

    fn child_changed(&self, is_busy: bool) {
        self.update(|state| {
            if is_busy {
                state.busy_children += 1;
            } else {
                state.busy_children -= 1;
            }
        });
    }

    /// Ends this activity. `resumes` tells that the guest goes on with the result right away.
    fn end(&self, resumes: bool) {
        let mut state = self.lock();
        if mem::replace(&mut state.ended, true) {
            return;
        }
        let was_busy = self.is_busy(&state);
        if let Some(parent) = &self.parent {
            parent.update(|parent| {
                parent.children -= 1;
                parent.busy_children -= usize::from(was_busy);
                parent.guest_waits &= !resumes;
            });
        }
    }

    /// Whether the guest runs or the server works for it.
    pub fn keeps_busy(&self) -> bool {
        self.is_busy(&self.lock())
    }

    /// Notes that this call awaits its guest until the returned guard is dropped.
    pub fn await_guest(&self) -> AwaitedGuest<'_> {
        self.update(|state| state.in_guest = true);
        AwaitedGuest(self)
    }

    /// Notes that the Store of this call has nothing left to run for now.
    pub fn note_idle_store(&self) {
        self.update(|state| state.guest_waits = state.in_guest);
    }

    /// Notes that code of the guest runs.
    pub fn note_running_guest(&self) {
        self.update(|state| state.guest_waits = false);
    }
}

pub struct AwaitedGuest<'a>(&'a Activity);

impl Drop for AwaitedGuest<'_> {
    fn drop(&mut self) {
        self.0.update(|state| {
            state.in_guest = false;
            state.guest_waits = false;
        });
    }
}

/// Counts a guest call as going on until dropped.
pub struct GuestCall {
    activity: Arc<Activity>,
    waiting: watch::Receiver<Waiting>,
}

impl GuestCall {
    pub fn start(parent: Option<Arc<Activity>>, admission: &RootAdmissionGuard) -> Self {
        let (sender, waiting) = watch::channel(Waiting::No);
        let kind = Kind::Call {
            chain: admission.root_hold(),
            waiting: sender,
        };
        Self {
            activity: Activity::start(kind, parent),
            waiting,
        }
    }

    pub const fn activity(&self) -> &Arc<Activity> {
        &self.activity
    }

    /// What the call waits for. The channel closes when the call has ended.
    pub fn waiting(&self) -> watch::Receiver<Waiting> {
        self.waiting.clone()
    }
}

impl Drop for GuestCall {
    fn drop(&mut self) {
        self.activity.end(false);
    }
}

/// Counts the server's work for an import as going on until dropped.
pub struct ImportWork(Arc<Activity>);

impl ImportWork {
    /// Starts work for the guest call whose import is being polled, and names what the guest
    /// calls it causes belong to. Work inside that of an import counts as part of it.
    pub fn start() -> (Option<Self>, Option<Arc<Activity>>) {
        let Some(call) = polled_guest() else {
            return (None, current_activity());
        };
        let import = Activity::start(Kind::Import, Some(call));
        (Some(Self(Arc::clone(&import))), Some(import))
    }

    /// Ends the work, polled by the Store that hands its result to the guest.
    pub fn finish(self) {
        self.0.end(true);
    }
}

impl Drop for ImportWork {
    fn drop(&mut self) {
        self.0.end(false);
    }
}
