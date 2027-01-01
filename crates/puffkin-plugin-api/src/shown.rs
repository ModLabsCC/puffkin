//! What NPCs, holograms and solid boxes have in common: players click them, and some show each player
//! texts of their own

use std::{
    cell::OnceCell,
    collections::BTreeMap,
    sync::{Arc, Mutex, Once},
    time::{Duration, Instant},
};

use crate::{
    Event, EventType, Player, TextComponent, events,
    ext::uuid::UuidKey,
    host::{event::EntityInteractionAction, uuid::Uuid},
    registry::{LocalBoxFuture, lock},
    runtime, scheduler,
};

/// Java clients report a click several times, once for each hand
pub const CLICK_PAUSE: Duration = Duration::from_millis(500);

pub type TextFor = Box<dyn Fn(&Player) -> TextComponent + Send + Sync>;

/// What happens with a player and the handle of what they clicked
pub type Action<S> = Arc<dyn Fn(Player, S) -> LocalBoxFuture<'static, ()> + Send + Sync>;

pub fn action<S: 'static>(run: impl AsyncFn(Player, S) + Send + Sync + 'static) -> Action<S> {
    let run = Arc::new(run);
    Arc::new(move |player, shown| {
        let run = Arc::clone(&run);
        Box::pin(async move { run(player, shown).await })
    })
}

static SHOWN: Mutex<Vec<Arc<dyn Shown>>> = Mutex::new(Vec::new());

pub trait Shown: Send + Sync {
    /// Whether this one was clicked, which has then done everything about it
    fn click(self: Arc<Self>, clicked: &Clicked) -> bool;
    fn update_for(&self, player: &Player);
    fn forget(&self, player: UuidKey);

    /// Whether it went away without the plugin
    fn is_gone(&self) -> bool {
        false
    }
}

pub struct Clicked {
    pub entity_id: i32,
    pub player: Player,
    pub is_attack: bool,
    uuid: OnceCell<Option<Uuid>>,
}

impl Clicked {
    /// Of an entity that the world knows
    pub fn uuid(&self) -> Option<Uuid> {
        *self.uuid.get_or_init(|| {
            let entity = self.player.get_world().get_entity_by_id(self.entity_id)?;
            Some(entity.get_uuid())
        })
    }
}

/// Lets it know of clicks and players from now on
pub fn add(shown: Arc<dyn Shown>) {
    static LISTENING: Once = Once::new();
    LISTENING.call_once(|| {
        events::listen_raw(EventType::PlayerInteractEntity, true, clicked);
        events::listen_raw(EventType::PlayerJoin, false, joined);
        events::listen_raw(EventType::PlayerLocaleChange, false, changed_language);
        events::listen_raw(EventType::PlayerLeave, false, left);
    });
    if let Ok(server) = runtime::server() {
        for player in server.get_all_players() {
            shown.update_for(&player);
        }
    }
    lock(&SHOWN).push(shown);
}

pub fn remove(shown: &Arc<dyn Shown>) {
    lock(&SHOWN).retain(|known| !Arc::ptr_eq(known, shown));
}

fn all() -> Vec<Arc<dyn Shown>> {
    lock(&SHOWN).clone()
}

async fn clicked(event: &Event) {
    let Ok(mut click) = event.get_player_interact_entity() else {
        return;
    };
    let clicked = Clicked {
        entity_id: click.entity_id,
        player: click.player.clone(),
        is_attack: click.action == EntityInteractionAction::Attack,
        uuid: OnceCell::new(),
    };
    if all().into_iter().any(|shown| shown.click(&clicked)) {
        click.cancelled = true;
        let _ = event.set_player_interact_entity(click);
    }
}

async fn joined(event: &Event) {
    lock(&SHOWN).retain(|shown| !shown.is_gone());
    if let Ok(join) = event.get_player_join() {
        update_for(&join.player);
    }
}

async fn changed_language(event: &Event) {
    if let Ok(change) = event.get_player_locale_change() {
        update_for(&change.player);
    }
}

fn update_for(player: &Player) {
    for shown in all() {
        shown.update_for(player);
    }
}

async fn left(event: &Event) {
    let Ok(leave) = event.get_player_leave() else {
        return;
    };
    let player = leave.player.get_id().key();
    for shown in all() {
        shown.forget(player);
    }
}

/// Runs an action once at a time for each player, with a pause between two runs
#[derive(Default)]
pub struct Pauses(Mutex<BTreeMap<UuidKey, Run>>);

impl Pauses {
    pub fn run<S>(self: &Arc<Self>, action: &Action<S>, player: Player, shown: S, pause: Duration) {
        let key = player.get_id().key();
        let may_run = (lock(&self.0).entry(key).or_default()).start(Instant::now(), pause);
        if may_run {
            let running = action(player, shown);
            let pauses = Arc::clone(self);
            scheduler::spawn(async move {
                running.await;
                if let Some(run) = lock(&pauses.0).get_mut(&key) {
                    run.is_running = false;
                }
            });
        }
    }

    pub fn forget(&self, player: UuidKey) {
        lock(&self.0).remove(&player);
    }
}

#[derive(Default)]
struct Run {
    started: Option<Instant>,
    is_running: bool,
}

impl Run {
    fn start(&mut self, now: Instant, pause: Duration) -> bool {
        let is_paused = (self.started).is_some_and(|started| now.duration_since(started) < pause);
        if self.is_running || is_paused {
            return false;
        }
        self.started = Some(now);
        self.is_running = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_waits_until_it_is_done_and_the_pause_is_over() {
        let mut run = Run::default();
        let start = Instant::now();
        let pause = Duration::from_secs(5);
        assert!(run.start(start, pause));
        assert!(!run.start(start + pause * 2, pause), "it still runs");
        run.is_running = false;
        assert!(!run.start(start + pause / 2, pause));
        assert!(run.start(start + pause, pause));
    }
}
