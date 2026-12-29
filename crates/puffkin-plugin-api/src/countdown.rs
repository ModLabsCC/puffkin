//! Time that runs out in front of everyone
//!
//! ```rust,ignore
//! let start = Countdown::new(Duration::from_secs(10))
//!     .for_players(|| arena().players())
//!     .action_bar(|_, seconds| format!("<yellow>Starts in {seconds}").into())
//!     .sound(Sound::BlockNoteBlockHat, 5)
//!     .on_end(async |_| arena().start().await)
//!     .start();
//! // Somebody left
//! start.stop();
//! ```
//!
//! It counts in real time. A server that cannot keep up leaves out a second and does not take longer
//!
//! # After a restart
//!
//! [`start_saved`](Countdown::start_saved) keeps it in the file `countdowns.json` of the plugin. Time
//! also passes while the server is not running. Call [`go_on`](Countdown::go_on) in
//! [`on_load`](crate::Plugin::on_load), which ends the countdown at once if its time was over
//! before
//!
//! ```rust,ignore
//! let event = || Countdown::new(Duration::from_hours(72)).on_end(async |_| open_the_portal().await);
//! event().go_on("portal")?;
//! // Later, in a command
//! event().start_saved("portal")?;
//! ```

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{
    Player, Result, ScreenText, Server, TextComponent, TextPart,
    boss_bar::{BossBar, BossBarColor, BossBarDivision},
    cooldown::{millis, now},
    ext::uuid::UuidKey,
    files,
    host::sounds::{Sound, SoundCategory},
    logging::{LogLevel, log},
    registry::{LocalBoxFuture, lock},
    runtime,
    scheduler::{self, MILLIS_PER_TICK},
};

const FILE: &str = "countdowns.json";
const MILLIS_PER_SECOND: u64 = 1_000;
/// Longer than a second, so that a text does not blink when the next one is a little late
const TEXT_TIME: Duration = Duration::from_secs(2);
const TITLE_TICKS: i32 = 40;

/// Those with an id, which has one at a time
static SAVED: Mutex<BTreeMap<String, RunningCountdown>> = Mutex::new(BTreeMap::new());

type Players = Box<dyn Fn() -> Vec<Player> + Send + Sync>;
type Text = Box<dyn Fn(&Player, u64) -> TextComponent + Send + Sync>;
type Action = Box<dyn Fn(RunningCountdown) -> LocalBoxFuture<'static, ()> + Send + Sync>;

fn action(run: impl AsyncFn(RunningCountdown) + Send + Sync + 'static) -> Action {
    let run = Arc::new(run);
    Box::new(move |countdown| {
        let run = Arc::clone(&run);
        Box::pin(async move { run(countdown).await })
    })
}

/// A countdown to be started, see the [module docs](self)
#[must_use = "a countdown runs once it is started"]
pub struct Countdown {
    time: Duration,
    players: Option<Players>,
    action_bar: Option<Text>,
    title: Option<Text>,
    boss_bar: Option<(BossBarColor, Text)>,
    sound: Option<(Sound, u64)>,
    on_second: Option<Action>,
    on_end: Option<Action>,
    on_stop: Option<Action>,
}

impl Countdown {
    pub const fn new(time: Duration) -> Self {
        Self {
            time,
            players: None,
            action_bar: None,
            title: None,
            boss_bar: None,
            sound: None,
            on_second: None,
            on_end: None,
            on_stop: None,
        }
    }

    /// Who sees and hears it. The closure runs each second. Without it, that is everyone on the
    /// server
    pub fn for_players(
        mut self,
        players: impl Fn() -> Vec<Player> + Send + Sync + 'static,
    ) -> Self {
        self.players = Some(Box::new(players));
        self
    }

    /// Shows a text above the hotbar, which gets the player and the seconds that are left
    ///
    /// It is a [`TextPart`](crate::TextPart) that covers the others at place 0
    pub fn action_bar(
        mut self,
        text: impl Fn(&Player, u64) -> TextComponent + Send + Sync + 'static,
    ) -> Self {
        self.action_bar = Some(Box::new(text));
        self
    }

    /// Shows a large text in the middle, which gets the player and the seconds that are left
    pub fn title(
        mut self,
        text: impl Fn(&Player, u64) -> TextComponent + Send + Sync + 'static,
    ) -> Self {
        self.title = Some(Box::new(text));
        self
    }

    /// Shows a boss bar that gets shorter. Its text gets the player and the seconds that are left
    pub fn boss_bar(
        mut self,
        color: BossBarColor,
        text: impl Fn(&Player, u64) -> TextComponent + Send + Sync + 'static,
    ) -> Self {
        self.boss_bar = Some((color, Box::new(text)));
        self
    }

    /// Plays a sound in each of the last seconds
    pub const fn sound(mut self, sound: Sound, last_seconds: u64) -> Self {
        self.sound = Some((sound, last_seconds));
        self
    }

    /// Runs a closure each second, also right at the start but not at the end
    pub fn on_second(
        mut self,
        run: impl AsyncFn(RunningCountdown) + Send + Sync + 'static,
    ) -> Self {
        self.on_second = Some(action(run));
        self
    }

    /// Runs a closure when the time is over
    pub fn on_end(mut self, run: impl AsyncFn(RunningCountdown) + Send + Sync + 'static) -> Self {
        self.on_end = Some(action(run));
        self
    }

    /// Runs a closure when [`RunningCountdown::stop`] ends it early
    pub fn on_stop(mut self, run: impl AsyncFn(RunningCountdown) + Send + Sync + 'static) -> Self {
        self.on_stop = Some(action(run));
        self
    }

    #[expect(
        clippy::must_use_candidate,
        reason = "it runs, whether somebody wants to stop it or not"
    )]
    pub fn start(self) -> RunningCountdown {
        let clock = Clock::new(self.time, Instant::now());
        self.run(clock, None)
    }

    /// Starts one that [`go_on`](Self::go_on) finds after a restart, with an id of your choice. It
    /// replaces one with the same id
    ///
    /// # Errors
    ///
    /// If the file cannot be read or written, for which it takes the permission
    /// [`FS_WRITE_DATA`](crate::permissions::FS_WRITE_DATA)
    pub fn start_saved(self, id: &str) -> Result<RunningCountdown> {
        let clock = Clock::new(self.time, Instant::now());
        replace(id, clock)?;
        Ok(self.run(clock, Some(id.to_owned())))
    }

    /// Goes on with one that was [saved](Self::start_saved), or returns `None` if there is none
    ///
    /// # Errors
    ///
    /// If the file cannot be read or written
    pub fn go_on(self, id: &str) -> Result<Option<RunningCountdown>> {
        let saved = files::load_json::<BTreeMap<String, Saved>>(FILE)?;
        let Some(saved) = saved.get(id) else {
            return Ok(None);
        };
        let clock = saved.clock(now(), Instant::now());
        replace(id, clock)?;
        Ok(Some(self.run(clock, Some(id.to_owned()))))
    }

    fn run(self, clock: Clock, id: Option<String>) -> RunningCountdown {
        let countdown = RunningCountdown(Arc::new(State {
            countdown: self,
            id,
            run: Mutex::new(Run {
                clock: Some(clock),
                task: None,
                number: 0,
            }),
            boss_bars: Mutex::default(),
        }));
        if let Some(id) = &countdown.0.id {
            lock(&SAVED).insert(id.clone(), countdown.clone());
        }
        countdown.go();
        countdown
    }
}

/// How much time is left
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
    Running { ends_at: Instant },
    Paused { left: Duration },
}

impl Clock {
    fn new(time: Duration, now: Instant) -> Self {
        Self::Running {
            ends_at: now + time,
        }
    }

    fn left(self, now: Instant) -> Duration {
        match self {
            Self::Running { ends_at } => ends_at.saturating_duration_since(now),
            Self::Paused { left } => left,
        }
    }

    fn with_left(self, left: Duration, now: Instant) -> Self {
        match self {
            Self::Running { .. } => Self::new(left, now),
            Self::Paused { .. } => Self::Paused { left },
        }
    }
}

/// The full seconds that are left. A run is some milliseconds early or late
fn seconds(left: Duration) -> u64 {
    (millis(left) + MILLIS_PER_SECOND / 2) / MILLIS_PER_SECOND
}

/// Until the next second begins
fn ticks_to_next(left: Duration) -> u64 {
    let next = seconds(left).saturating_sub(1) * MILLIS_PER_SECOND;
    let wait = millis(left).saturating_sub(next);
    wait.div_ceil(MILLIS_PER_TICK).max(1)
}

/// A countdown in the file
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Saved {
    /// In milliseconds since 1970
    EndsAt(u64),
    /// In milliseconds, for one that is paused
    Left(u64),
}

impl Saved {
    fn new(clock: Clock, now: u64) -> Self {
        let left = millis(clock.left(Instant::now()));
        match clock {
            Clock::Running { .. } => Self::EndsAt(now.saturating_add(left)),
            Clock::Paused { .. } => Self::Left(left),
        }
    }

    fn clock(self, now: u64, instant: Instant) -> Clock {
        match self {
            Self::EndsAt(end) => {
                Clock::new(Duration::from_millis(end.saturating_sub(now)), instant)
            }
            Self::Left(left) => Clock::Paused {
                left: Duration::from_millis(left),
            },
        }
    }
}

fn save(id: &str, clock: Option<Clock>) -> Result<()> {
    let mut saved = files::load_json::<BTreeMap<String, Saved>>(FILE)?;
    match clock {
        Some(clock) => saved.insert(id.to_owned(), Saved::new(clock, now())),
        None => saved.remove(id),
    };
    files::save_json(FILE, &saved)
}

/// Saves one that is about to start and takes away the one that has its id
fn replace(id: &str, clock: Clock) -> Result<()> {
    let before = lock(&SAVED).get(id).cloned();
    if let Some(before) = before.and_then(|before| before.finish()) {
        before.clear();
    }
    save(id, Some(clock))
}

struct Run {
    /// `None` when it is over
    clock: Option<Clock>,
    task: Option<u32>,
    /// A task that began before the last change does nothing any more
    number: u32,
}

struct State {
    countdown: Countdown,
    id: Option<String>,
    run: Mutex<Run>,
    /// Each player has their own, because the texts can be different
    boss_bars: Mutex<BTreeMap<UuidKey, BossBar>>,
}

/// A [`Countdown`] that runs or has a pause
#[derive(Clone)]
pub struct RunningCountdown(Arc<State>);

impl RunningCountdown {
    /// The time that is left, which is zero when it is over
    #[must_use]
    pub fn left(&self) -> Duration {
        let clock = lock(&self.0.run).clock;
        clock.map_or(Duration::ZERO, |clock| clock.left(Instant::now()))
    }

    /// The seconds that are left, as everyone sees them
    #[must_use]
    pub fn seconds(&self) -> u64 {
        seconds(self.left())
    }

    /// Whether it has neither ended nor been stopped. That is also so in a pause
    #[must_use]
    pub fn is_running(&self) -> bool {
        lock(&self.0.run).clock.is_some()
    }

    #[must_use]
    pub fn is_paused(&self) -> bool {
        matches!(lock(&self.0.run).clock, Some(Clock::Paused { .. }))
    }

    /// Changes the time that is left. A boss bar is full again if that is more than before the start
    pub fn set_left(&self, left: Duration) {
        self.change(|clock, now| clock.with_left(left, now));
    }

    /// Holds it until [`resume`](Self::resume)
    pub fn pause(&self) {
        self.change(|clock, now| Clock::Paused {
            left: clock.left(now),
        });
    }

    pub fn resume(&self) {
        self.change(|clock, now| Clock::new(clock.left(now), now));
    }

    /// Ends it early, which runs [`Countdown::on_stop`]
    pub fn stop(&self) {
        if let Some(countdown) = self.finish() {
            countdown.clear();
            scheduler::spawn(async move {
                if let Some(on_stop) = &countdown.0.countdown.on_stop {
                    on_stop(countdown.clone()).await;
                }
            });
        }
    }

    /// Everyone who sees it right now
    #[must_use]
    pub fn players(&self) -> Vec<Player> {
        self.0.countdown.players.as_ref().map_or_else(
            || runtime::server().map_or_else(|_| Vec::new(), Server::get_all_players),
            |players| players(),
        )
    }

    fn change(&self, change: impl FnOnce(Clock, Instant) -> Clock) {
        let clock = {
            let mut run = lock(&self.0.run);
            let Some(before) = run.clock else {
                return;
            };
            let clock = change(before, Instant::now());
            run.clock = Some(clock);
            clock
        };
        self.save(Some(clock));
        self.go();
    }

    fn save(&self, clock: Option<Clock>) {
        if let Some(id) = &self.0.id
            && let Err(error) = save(id, clock)
        {
            let text = format!("The countdown {id} will be wrong after a restart: {error}");
            log(LogLevel::Error, &text);
        }
    }

    /// Returns this countdown if it was not over yet
    fn finish(&self) -> Option<Self> {
        let task = {
            let mut run = lock(&self.0.run);
            run.clock.take()?;
            run.number += 1;
            run.task.take()
        };
        if let Some(task) = task {
            scheduler::cancel_task(task);
        }
        if let Some(id) = &self.0.id {
            lock(&SAVED).remove(id);
        }
        self.save(None);
        Some(self.clone())
    }

    /// Shows the time and waits for the next second, in place of what it waited for before
    fn go(&self) {
        let (number, task) = {
            let mut run = lock(&self.0.run);
            run.number += 1;
            (run.number, run.task.take())
        };
        if let Some(task) = task {
            scheduler::cancel_task(task);
        }
        let countdown = self.clone();
        scheduler::spawn(async move { countdown.second(number).await });
    }

    async fn second(self, number: u32) {
        let left = {
            let mut run = lock(&self.0.run);
            let Some(clock) = run.clock else {
                return;
            };
            if run.number != number {
                return;
            }
            let left = clock.left(Instant::now());
            if seconds(left) > 0 {
                let countdown = self.clone();
                let run_next = move |_| countdown.second(number);
                // In a pause, the texts still have to stay
                run.task = Some(scheduler::schedule_delayed_task(
                    ticks_to_next(left),
                    run_next,
                ));
            }
            left
        };
        if seconds(left) > 0 {
            self.show(left).await;
            if !self.is_paused()
                && let Some(on_second) = &self.0.countdown.on_second
            {
                on_second(self.clone()).await;
            }
        } else if let Some(countdown) = self.finish() {
            countdown.clear();
            if let Some(on_end) = &countdown.0.countdown.on_end {
                on_end(countdown.clone()).await;
            }
        }
    }

    fn part_name(&self) -> String {
        format!("countdown-{:p}", Arc::as_ptr(&self.0))
    }

    async fn show(&self, left: Duration) {
        let countdown = &self.0.countdown;
        let (players, seconds, is_paused) = (self.players(), seconds(left), self.is_paused());
        for player in &players {
            if let Some(text) = &countdown.action_bar {
                let part = TextPart::new(self.part_name(), text(player, seconds));
                player.show_part(ScreenText::ActionBar, part.lasting(TEXT_TIME));
            }
            if let Some(text) = &countdown.title {
                player.send_title_animation(0, TITLE_TICKS, 0);
                player.show_title(text(player, seconds));
            }
            if let Some((sound, last_seconds)) = countdown.sound
                && seconds <= last_seconds
                && !is_paused
            {
                player.play_sound(sound, SoundCategory::Master, 1.0, 1.0);
            }
        }
        if let Some((color, text)) = &countdown.boss_bar {
            let part = left.as_secs_f32() / countdown.time.as_secs_f32().max(f32::EPSILON);
            self.show_boss_bars(&players, *color, part.min(1.0), |player| {
                text(player, seconds)
            })
            .await;
        }
    }

    async fn show_boss_bars(
        &self,
        players: &[Player],
        color: BossBarColor,
        part: f32,
        text: impl Fn(&Player) -> TextComponent,
    ) {
        // Those who are not in the list any more lose theirs, because dropping it hides it
        let mut before = std::mem::take(&mut *lock(&self.0.boss_bars));
        let mut boss_bars = BTreeMap::new();
        for player in players {
            let key = player.get_id().key();
            let boss_bar = if let Some(boss_bar) = before.remove(&key) {
                boss_bar.set_title(text(player)).await;
                boss_bar.set_health(part).await;
                boss_bar
            } else {
                let boss_bar = BossBar::new(text(player), color, BossBarDivision::NoDivision);
                boss_bar.set_health(part).await;
                boss_bar.add_player(player.clone()).await;
                boss_bar
            };
            boss_bars.insert(key, boss_bar);
        }
        // It can have ended in the meantime
        if self.is_running() {
            *lock(&self.0.boss_bars) = boss_bars;
        }
    }

    fn clear(&self) {
        let boss_bars = std::mem::take(&mut *lock(&self.0.boss_bars));
        drop(boss_bars);
        if self.0.countdown.action_bar.is_some() {
            for player in self.players() {
                player.remove_part(ScreenText::ActionBar, &self.part_name());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Clock, Saved, seconds, ticks_to_next};

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn every_second_comes_once_even_if_the_server_is_a_little_late() {
        let mut left = SECOND * 3;
        let mut shown = Vec::new();
        for late in [0, 40, 90, 20] {
            shown.push(seconds(left));
            let wait = Duration::from_millis(ticks_to_next(left) * 50 + late);
            left = left.saturating_sub(wait);
        }
        assert_eq!(shown, [3, 2, 1, 0]);
        // A second that took far too long is left out
        assert_eq!(seconds(Duration::from_millis(1_200)), 1);
    }

    #[test]
    fn nothing_passes_in_a_pause() {
        let start = Instant::now();
        let paused = Clock::Paused {
            left: Clock::new(SECOND * 10, start).left(start + SECOND * 4),
        };
        assert_eq!(paused.left(start + SECOND * 60), SECOND * 6);
        let resumed = Clock::new(paused.left(start), start + SECOND * 60);
        assert_eq!(resumed.left(start + SECOND * 61), SECOND * 5);
        assert_eq!(resumed.left(start + SECOND * 90), Duration::ZERO);
        assert_eq!(
            paused.with_left(SECOND, start),
            Clock::Paused { left: SECOND }
        );
    }

    #[test]
    fn a_saved_one_goes_on_in_real_time() -> Result<(), String> {
        let now = Instant::now();
        let text = |clock| serde_json::to_string(&Saved::new(clock, 5_000));
        let error = |error: serde_json::Error| error.to_string();
        let paused = text(Clock::Paused { left: SECOND }).map_err(error)?;
        assert_eq!(paused, r#"{"left":1000}"#);
        let saved: Saved = serde_json::from_str(r#"{"ends_at":65000}"#).map_err(error)?;
        // The server slept for 20 seconds
        assert_eq!(saved.clock(25_000, now).left(now), SECOND * 40);
        assert_eq!(saved.clock(90_000, now).left(now), Duration::ZERO);
        Ok(())
    }
}
