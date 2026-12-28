//! Lets a thread collect the small packets about entities before it hands them over.
//!
//! Many threads send the changes of entities at the same time. If each packet takes the lock of
//! its player, they wait for each other longer than they work.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use bytes::Bytes;

use super::JavaClient;
use super::outgoing::TickPackets;
use crate::entity::player::Player;

/// With more players than this, threads rarely want the lock of the same one.
pub const MAX_BATCHED_PLAYERS: usize = 32;

/// The packets for each player. Entries without one only keep their memory.
type Collected = Vec<(Option<Arc<Player>>, TickPackets)>;

thread_local! {
    static COLLECTED: RefCell<Option<Collected>> = const { RefCell::new(None) };
    static SPARE: Cell<Collected> = const { Cell::new(Vec::new()) };
}

/// While this exists, the thread collects tracked packets. Dropping it hands them over.
pub struct TrackedBatch;

impl TrackedBatch {
    pub fn start() -> Self {
        COLLECTED.set(Some(SPARE.take()));
        Self
    }
}

impl Drop for TrackedBatch {
    fn drop(&mut self) {
        let mut collected = COLLECTED.take().unwrap_or_default();
        for (player, packets) in &mut collected {
            if let Some(player) = player.take()
                && let Some(client) = player.client.java()
            {
                client.enqueue_collected(packets);
            }
        }
        SPARE.set(collected);
    }
}

/// Keeps `data` for the end of the batch. `false` if this thread has none.
pub(super) fn collect(client: &JavaClient, data: &Bytes, len: u8) -> bool {
    COLLECTED.with_borrow_mut(|collected| {
        let Some(collected) = collected else {
            return false;
        };
        let index = position(collected, client).or_else(|| {
            let player = client.player.load().as_ref().clone()?;
            let free = collected.iter().position(|(player, _)| player.is_none());
            let index = free.unwrap_or_else(|| {
                collected.push((None, TickPackets::default()));
                collected.len() - 1
            });
            collected[index].0 = Some(player);
            Some(index)
        });
        if let Some(index) = index {
            collected[index].1.push(data, len);
        }
        index.is_some()
    })
}

/// Runs `take` on what this thread collected for `client`, because another packet follows.
pub(super) fn hand_over(client: &JavaClient, take: impl FnOnce(&mut TickPackets)) {
    COLLECTED.with_borrow_mut(|collected| {
        if let Some(collected) = collected
            && let Some(index) = position(collected, client)
        {
            take(&mut collected[index].1);
        }
    });
}

fn position(collected: &Collected, client: &JavaClient) -> Option<usize> {
    collected.iter().position(|(player, _)| {
        player
            .as_ref()
            .and_then(|player| player.client.java())
            .is_some_and(|other| std::ptr::eq(other, client))
    })
}
