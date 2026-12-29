//! Several sounds one after another
//!
//! ```rust,ignore
//! let win = Melody::new()
//!     .note(Sound::BlockNoteBlockHarp, 6)
//!     .pause(Duration::from_millis(150))
//!     .note(Sound::BlockNoteBlockHarp, 10)
//!     .pause(Duration::from_millis(150))
//!     .sound(Sound::EntityPlayerLevelup, 1.0);
//! win.play(&player);
//!
//! let song = win.play_at(&world, (0.5, 70.0, 0.5));
//! song.stop();
//! ```
//!
//! A pause takes full ticks, which are 50 milliseconds. Sounds without a pause between them play
//! together

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::{
    Player, World,
    common::Position,
    cooldown::millis,
    host::sounds::{Sound, SoundCategory},
    registry::lock,
    runtime,
    scheduler::{self, MILLIS_PER_TICK},
    uuid::Uuid,
};

/// Of a note block, whose notes go one octave down and one up
const NOTES_PER_OCTAVE: f32 = 12.0;

#[derive(Clone, Debug)]
struct Note {
    tick: u64,
    sound: Sound,
    pitch: f32,
    volume: f32,
}

/// Sounds with pauses, see the [module docs](self)
#[derive(Clone, Debug)]
#[must_use = "a melody has to be played"]
pub struct Melody {
    notes: Vec<Note>,
    time: Duration,
    volume: f32,
    category: SoundCategory,
}

impl Default for Melody {
    fn default() -> Self {
        Self::new()
    }
}

impl Melody {
    pub const fn new() -> Self {
        Self {
            notes: Vec::new(),
            time: Duration::ZERO,
            volume: 1.0,
            category: SoundCategory::Master,
        }
    }

    /// Adds a sound. A pitch of 1 is the normal one, 0.5 the lowest and 2 the highest
    pub fn sound(mut self, sound: Sound, pitch: f32) -> Self {
        let note = Note {
            tick: millis(self.time) / MILLIS_PER_TICK,
            sound,
            pitch,
            volume: self.volume,
        };
        self.notes.push(note);
        self
    }

    /// Adds a sound with the pitch that a note block has after this many clicks, from 0 to 24
    pub fn note(self, sound: Sound, clicks: u8) -> Self {
        let from_middle = f32::from(clicks) - NOTES_PER_OCTAVE;
        self.sound(sound, (from_middle / NOTES_PER_OCTAVE).exp2())
    }

    /// Waits before the next sound
    pub const fn pause(mut self, time: Duration) -> Self {
        self.time = self.time.saturating_add(time);
        self
    }

    /// How loud the next sounds are. Without it, that is 1. More than that is not louder but can be
    /// heard from farther away with [`play_at`](Self::play_at)
    pub const fn volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    /// Which of the volume sliders of the players it follows
    pub const fn category(mut self, category: SoundCategory) -> Self {
        self.category = category;
        self
    }

    /// Plays it to one player, wherever they go
    pub fn play(&self, player: &Player) -> PlayingMelody {
        self.play_to([player])
    }

    /// Plays it to some players at once, wherever they go
    pub fn play_to<'a>(&self, players: impl IntoIterator<Item = &'a Player>) -> PlayingMelody {
        let players = players.into_iter().map(Player::get_id).collect();
        self.begin(Listeners::Players(players))
    }

    /// Plays it at a place, for everyone who is near
    pub fn play_at(&self, world: &World, position: Position) -> PlayingMelody {
        self.begin(Listeners::Near(world.get_uuid(), position))
    }

    fn begin(&self, listeners: Listeners) -> PlayingMelody {
        let melody = PlayingMelody(Arc::new(Playing {
            melody: self.clone(),
            listeners,
            task: Mutex::new(None),
        }));
        melody.go_on(0, 0);
        melody
    }
}

#[derive(Debug)]
enum Listeners {
    Players(Vec<Uuid>),
    Near(Uuid, Position),
}

impl Listeners {
    fn hear(&self, note: &Note, category: SoundCategory) {
        let Ok(server) = runtime::server() else {
            return;
        };
        match self {
            Self::Players(players) => {
                for player in players
                    .iter()
                    .filter_map(|id| server.get_player_by_uuid(*id))
                {
                    player.play_sound(note.sound, category, note.volume, note.pitch);
                }
            }
            Self::Near(world, position) => {
                if let Some(world) = server.get_world_by_uuid(*world) {
                    world.play_sound(note.sound, category, *position, note.volume, note.pitch);
                }
            }
        }
    }
}

#[derive(Debug)]
struct Playing {
    melody: Melody,
    listeners: Listeners,
    /// The one that plays the next notes
    task: Mutex<Option<u32>>,
}

/// A [`Melody`] that somebody hears. It goes on when you drop this
#[derive(Clone, Debug)]
pub struct PlayingMelody(Arc<Playing>);

impl PlayingMelody {
    /// Leaves out the rest of it. A sound that has begun still ends
    pub fn stop(&self) {
        let task = lock(&self.0.task).take();
        if let Some(task) = task {
            scheduler::cancel_task(task);
        }
    }

    /// Whether there are still sounds to come
    #[must_use]
    pub fn is_playing(&self) -> bool {
        lock(&self.0.task).is_some()
    }

    /// Plays the notes of this tick, beginning with the one at `index`, and waits for the next ones
    fn go_on(&self, mut index: usize, tick: u64) {
        let Playing {
            melody, listeners, ..
        } = &*self.0;
        while let Some(note) = melody.notes.get(index).filter(|note| note.tick == tick) {
            listeners.hear(note, melody.category);
            index += 1;
        }
        *lock(&self.0.task) = melody.notes.get(index).map(|note| {
            let (playing, next) = (self.clone(), note.tick);
            scheduler::schedule_delayed_task(next - tick, move |_| async move {
                playing.go_on(index, next);
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Melody;
    use crate::host::sounds::Sound;

    #[test]
    fn short_pauses_add_up() {
        let pause = Duration::from_millis(125);
        let mut melody = Melody::new().note(Sound::BlockNoteBlockHarp, 0);
        for clicks in [12, 24, 6] {
            melody = melody.pause(pause).note(Sound::BlockNoteBlockHarp, clicks);
        }
        let ticks: Vec<_> = melody.notes.iter().map(|note| note.tick).collect();
        assert_eq!(ticks, [0, 2, 5, 7]);
        let pitches: Vec<_> = melody.notes.iter().map(|note| note.pitch).collect();
        assert_eq!(pitches[..3], [0.5, 1.0, 2.0]);
        assert!((pitches[3] - 0.707_106_77).abs() < f32::EPSILON);
    }
}
