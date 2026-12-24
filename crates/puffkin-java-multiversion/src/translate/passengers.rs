//! `SET_PASSENGERS`, a link from each passenger to its vehicle before 1.9.

use std::collections::hash_map::Entry;

use pumpkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use rustc_hash::FxHashMap;

const NO_VEHICLE: i32 = -1;

/// The passengers of each vehicle, by entity id.
#[derive(Default)]
pub struct Passengers(FxHashMap<i32, Vec<i32>>);

impl Passengers {
    /// Forgets every vehicle, when the client leaves the world.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Payloads of `SET_ENTITY_LINK` that change the passengers to those of a current
    /// `SET_PASSENGERS`.
    pub fn links_from_current(&mut self, mut payload: &[u8]) -> Option<Vec<Vec<u8>>> {
        let vehicle = payload.get_var_int().ok()?.0;
        let count = payload.get_var_int().ok()?.0;
        let passengers = (0..count)
            .map(|_| payload.get_var_int().ok().map(|VarInt(id)| id))
            .collect::<Option<Vec<_>>>()?;

        let before = match self.0.entry(vehicle) {
            Entry::Occupied(entry) if passengers.is_empty() => entry.remove(),
            Entry::Occupied(mut entry) => entry.insert(passengers.clone()),
            Entry::Vacant(entry) => {
                if !passengers.is_empty() {
                    entry.insert(passengers.clone());
                }
                Vec::new()
            }
        };
        let left = before
            .iter()
            .filter(|passenger| !passengers.contains(passenger))
            .map(|&passenger| (passenger, NO_VEHICLE));
        // These clients seat one passenger
        let seated = passengers
            .first()
            .filter(|passenger| before.first() != Some(passenger))
            .map(|&passenger| (passenger, vehicle));
        left.chain(seated)
            .map(|(passenger, vehicle)| link(passenger, vehicle))
            .collect()
    }
}

fn link(passenger: i32, vehicle: i32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.write_i32_be(passenger).ok()?;
    out.write_i32_be(vehicle).ok()?;
    out.write_bool(false).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_follow_changes() {
        let mut passengers = Passengers::default();
        let mut links = |payload: &[u8]| passengers.links_from_current(payload).unwrap();
        let linked = |passenger: u8, vehicle: i32| {
            [&[0, 0, 0, passenger][..], &vehicle.to_be_bytes(), &[0]].concat()
        };
        assert_eq!(links(&[5, 1, 7]), [linked(7, 5)]);
        assert!(links(&[5, 1, 7]).is_empty());
        assert_eq!(links(&[5, 1, 8]), [linked(7, NO_VEHICLE), linked(8, 5)]);
        assert_eq!(links(&[5, 0]), [linked(8, NO_VEHICLE)]);
        assert!(links(&[5, 0]).is_empty());
    }
}
