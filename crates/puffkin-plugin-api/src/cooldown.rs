//! Things that a player or anything else cannot do again right away
//!
//! ```rust,ignore
//! static DASH: Cooldowns = Cooldowns::new(Duration::from_secs(10));
//! /// Still counts after a restart
//! static DAILY_KIT: Cooldowns = Cooldowns::saved("daily-kit", Duration::from_hours(24));
//!
//! match DASH.start(&player) {
//!     Ok(()) => dash(&player),
//!     Err(left) => player.show_actionbar(format!("<red>{} seconds left", left.as_secs() + 1).into()),
//! }
//! ```
//!
//! For a message that would come again and again, see [`Player::send_rarely`]

use std::{
    collections::BTreeMap,
    fmt::Display,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    Player, files,
    logging::{LogLevel, log},
    messages::{MessageKind, Tell},
    registry::lock,
};

const FOLDER: &str = "cooldowns";
/// Those that are over are forgotten each time there are twice as many as after the last time
const MIN_FORGET_AT: usize = 64;

static RECENT_MESSAGES: Cooldowns = Cooldowns::new(Duration::ZERO);

/// A cooldown for each player or for each of anything else, see the [module docs](self)
///
/// It counts in real time, also while the server is not running
pub struct Cooldowns {
    file: Option<&'static str>,
    time: Duration,
    ends: Mutex<Option<Ends>>,
}

impl Cooldowns {
    /// Cooldowns that take this long and end when the plugin unloads
    #[must_use]
    pub const fn new(time: Duration) -> Self {
        Self {
            file: None,
            time,
            ends: Mutex::new(None),
        }
    }

    /// Cooldowns that go on after a restart
    ///
    /// They are in the folder `cooldowns` of the plugin, in a file with this name. That takes the
    /// permission [`FS_WRITE_DATA`](crate::permissions::FS_WRITE_DATA)
    #[must_use]
    pub const fn saved(name: &'static str, time: Duration) -> Self {
        Self {
            file: Some(name),
            time,
            ends: Mutex::new(None),
        }
    }

    /// Starts the cooldown, unless it still runs
    ///
    /// # Errors
    ///
    /// The time that is left if it still runs
    pub fn start(&self, of: &(impl CooldownKey + ?Sized)) -> Result<(), Duration> {
        self.start_with(of, self.time)
    }

    /// Starts the cooldown with another time, such as for players with a certain rank
    ///
    /// # Errors
    ///
    /// The time that is left if it still runs
    pub fn start_with(
        &self,
        of: &(impl CooldownKey + ?Sized),
        time: Duration,
    ) -> Result<(), Duration> {
        self.with_ends(|ends| {
            ends.start(of.cooldown_key(), now(), time)?;
            self.save(ends);
            Ok(())
        })
    }

    /// The time that is left, or `None` if it does not run
    #[must_use]
    pub fn left(&self, of: &(impl CooldownKey + ?Sized)) -> Option<Duration> {
        self.with_ends(|ends| ends.left(&of.cooldown_key(), now()))
    }

    /// Ends it early
    pub fn reset(&self, of: &(impl CooldownKey + ?Sized)) {
        self.with_ends(|ends| {
            if ends.by_key.remove(&of.cooldown_key()).is_some() {
                self.save(ends);
            }
        });
    }

    fn with_ends<T>(&self, run: impl FnOnce(&mut Ends) -> T) -> T {
        let mut ends = lock(&self.ends);
        run(ends.get_or_insert_with(|| self.load()))
    }

    fn load(&self) -> Ends {
        let by_key = self.file.map(|file| files::load_json(&path(file)));
        match by_key {
            Some(Ok(by_key)) => Ends::new(by_key, true),
            Some(Err(error)) => {
                log_error(&error);
                // Saving would replace what is in the file
                Ends::new(BTreeMap::new(), false)
            }
            None => Ends::new(BTreeMap::new(), false),
        }
    }

    fn save(&self, ends: &Ends) {
        if let Some(file) = self.file
            && ends.is_saved
            && let Err(error) = files::save_json(&path(file), &ends.by_key)
        {
            log_error(&error);
        }
    }
}

fn path(file: &str) -> String {
    format!("{FOLDER}/{file}.json")
}

fn log_error(error: &str) {
    let text = format!("Cooldowns are only kept until the next restart: {error}");
    log(LogLevel::Error, &text);
}

/// In milliseconds since 1970
pub(crate) fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, millis)
}

pub(crate) fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

struct Ends {
    by_key: BTreeMap<String, u64>,
    is_saved: bool,
    forget_at: usize,
}

impl Ends {
    const fn new(by_key: BTreeMap<String, u64>, is_saved: bool) -> Self {
        Self {
            by_key,
            is_saved,
            forget_at: MIN_FORGET_AT,
        }
    }

    fn left(&self, key: &str, now: u64) -> Option<Duration> {
        let left = self.by_key.get(key)?.saturating_sub(now);
        (left > 0).then(|| Duration::from_millis(left))
    }

    fn start(&mut self, key: String, now: u64, time: Duration) -> Result<(), Duration> {
        if let Some(left) = self.left(&key, now) {
            return Err(left);
        }
        if self.by_key.len() >= self.forget_at {
            self.by_key.retain(|_, end| *end > now);
            self.forget_at = (self.by_key.len() * 2).max(MIN_FORGET_AT);
        }
        self.by_key.insert(key, now.saturating_add(millis(time)));
        Ok(())
    }
}

/// Who or what has a cooldown of its own
///
/// A text can be anything, such as the name of an arena. Two of them together work as well: a
/// player and the name of an ability
pub trait CooldownKey {
    #[doc(hidden)]
    fn cooldown_key(&self) -> String;
}

impl CooldownKey for Player {
    fn cooldown_key(&self) -> String {
        self.get_id().to_string()
    }
}

impl CooldownKey for str {
    fn cooldown_key(&self) -> String {
        self.to_owned()
    }
}

impl CooldownKey for String {
    fn cooldown_key(&self) -> String {
        self.clone()
    }
}

impl<T: CooldownKey + ?Sized> CooldownKey for &T {
    fn cooldown_key(&self) -> String {
        (**self).cooldown_key()
    }
}

impl<A: CooldownKey, B: CooldownKey> CooldownKey for (A, B) {
    fn cooldown_key(&self) -> String {
        format!("{} {}", self.0.cooldown_key(), self.1.cooldown_key())
    }
}

impl Player {
    /// Sends a message, unless this player got the same one within this time
    ///
    /// Use it for what happens many times in a row, such as a click on a block in an area where
    /// nobody may build. The text is `MiniMessage`. One with a number that changes is another text each
    /// time, so use [`tell_rarely`](Self::tell_rarely) for it
    pub fn send_rarely(&self, pause: Duration, text: &str) {
        if RECENT_MESSAGES.start_with(&(self, text), pause).is_ok() {
            self.send_system_message(text.into(), false);
        }
    }

    /// Sends one of the plugin's [messages](crate::messages), unless this player got it within this
    /// time
    pub fn tell_rarely(
        &self,
        pause: Duration,
        kind: MessageKind,
        key: &str,
        values: &[(&str, &dyn Display)],
    ) {
        if RECENT_MESSAGES.start_with(&(self, key), pause).is_ok() {
            self.tell_kind(kind, key, values);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs, time::Duration};

    use super::{Cooldowns, Ends, FOLDER, MIN_FORGET_AT};
    use crate::files::use_test_folder;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn it_only_starts_again_when_it_is_over() {
        let mut ends = Ends::new(BTreeMap::new(), false);
        assert_eq!(ends.start("a".into(), 5_000, SECOND), Ok(()));
        // Trying again does not make it longer
        let left = Duration::from_millis(400);
        assert_eq!(ends.start("a".into(), 5_600, SECOND), Err(left));
        assert_eq!(ends.left("a", 5_600), Some(left));
        assert_eq!(ends.start("b".into(), 5_600, SECOND), Ok(()));
        assert_eq!(ends.left("a", 6_000), None);
        assert_eq!(ends.start("a".into(), 6_000, SECOND), Ok(()));
    }

    #[test]
    fn those_that_are_over_do_not_pile_up() {
        let mut ends = Ends::new(BTreeMap::new(), false);
        for time in 0..10 * MIN_FORGET_AT as u64 {
            let _ = ends.start(time.to_string(), time * 1_000, SECOND);
        }
        assert!(ends.by_key.len() <= MIN_FORGET_AT);
    }

    #[test]
    fn it_goes_on_after_a_restart() -> crate::Result<()> {
        let folder = use_test_folder().join(FOLDER);
        let day = Duration::from_hours(24);
        let before = Cooldowns::saved("kit", day);
        assert_eq!(before.start(&("Alex", "kit")), Ok(()));
        before.reset("nobody");
        let after = Cooldowns::saved("kit", day);
        let left = after.left(&("Alex", "kit")).ok_or("Forgotten")?;
        assert!(left <= day && left > Duration::from_hours(23));
        after.reset(&("Alex", "kit"));
        assert_eq!(Cooldowns::saved("kit", day).left(&("Alex", "kit")), None);
        fs::remove_dir_all(folder).map_err(|error| error.to_string())
    }
}
