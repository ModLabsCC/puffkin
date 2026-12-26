//! How many chunk sections a player may still change.

/// The client sees sections, but the budget refills every tick.
const PARTS: i64 = 20;

/// Refills by the limit per second and holds at most one second of it. The client counts along
/// and slows down before it is empty.
pub struct SectionBudget {
    /// In parts of a section. Negative after more was used than was left.
    available: i64,
}

/// The sections to add on the client and the limit per second.
#[derive(Debug, PartialEq, Eq)]
pub struct BudgetUpdate {
    pub added: i32,
    pub limit: u32,
}

impl SectionBudget {
    /// A full budget and what tells the client about it.
    pub fn new(limit: u32) -> (Self, BudgetUpdate) {
        let budget = Self {
            available: i64::from(limit) * PARTS,
        };
        let update = BudgetUpdate {
            added: limit as i32,
            limit,
        };
        (budget, update)
    }

    /// Adds the share of one tick. Returns the update if the client has to know.
    pub fn refill(&mut self, limit: u32) -> Option<BudgetUpdate> {
        let limit_parts = i64::from(limit);
        let previous = self.available / PARTS;
        self.available = (self.available + limit_parts).min(limit_parts * PARTS);
        let added = self.available / PARTS - previous;
        (added != 0).then_some(BudgetUpdate {
            added: added as i32,
            limit,
        })
    }

    /// Takes the sections of an edit and follows a client that believes it has less left.
    /// Returns false if the player ignored the limit. Then nothing is taken, because the edit
    /// is not made.
    pub fn take(&mut self, sections: usize, client_available: Option<i32>, limit: u32) -> bool {
        let mut available = self.available - sections as i64 * PARTS;
        if let Some(client_available) = client_available {
            available = available.min(i64::from(client_available) * PARTS);
        }
        let within_limit = available >= -i64::from(limit) * PARTS;
        if within_limit {
            self.available = available;
        }
        within_limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_budget_refills_within_a_second() {
        let (mut budget, update) = SectionBudget::new(100);
        assert_eq!(
            update,
            BudgetUpdate {
                added: 100,
                limit: 100
            }
        );
        assert_eq!(budget.refill(100), None);
        assert!(budget.take(100, Some(0), 100));
        let added: i32 = (0..20)
            .filter_map(|_| budget.refill(100))
            .map(|update| update.added)
            .sum();
        assert_eq!(added, 100);
        assert_eq!(budget.refill(100), None);
    }

    #[test]
    fn slow_limits_only_tell_whole_sections() {
        let (mut budget, _) = SectionBudget::new(5);
        assert!(budget.take(5, Some(0), 5));
        let updates: Vec<_> = (0..8).map(|_| budget.refill(5).is_some()).collect();
        assert_eq!(
            updates,
            [false, false, false, true, false, false, false, true]
        );
    }

    #[test]
    fn only_clients_far_over_the_limit_are_refused() {
        let (mut budget, _) = SectionBudget::new(100);
        assert!(budget.take(200, Some(100), 100));
        assert!(!budget.take(1, Some(100), 100));
        // A lower count of the client wins, a higher one doesn't.
        let (mut budget, _) = SectionBudget::new(100);
        assert!(budget.take(10, Some(50), 100));
        assert!(budget.take(150, Some(100), 100));
        assert!(!budget.take(1, Some(1000), 100));
    }

    #[test]
    fn refused_edits_take_nothing() {
        let (mut budget, _) = SectionBudget::new(100);
        assert!(budget.take(150, None, 100));
        assert!(!budget.take(1000, None, 100));
        assert!(budget.take(50, None, 100));
        assert!(!budget.take(1, None, 100));
    }
}
