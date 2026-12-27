//! A mutex with values that others read without locking it.

use std::ops::{Deref, DerefMut};
use std::sync::{LockResult, Mutex, MutexGuard, PoisonError};

/// A value of which others mostly need a small part.
pub trait Publish {
    /// That part, in atomics.
    type Published: Default;

    fn publish(&self, published: &Self::Published);
}

/// A [`Mutex`] that updates a public copy of a part of its value whenever a guard drops, so that
/// many threads can read that part without waiting for each other.
pub struct PublishedMutex<T: Publish> {
    value: Mutex<T>,
    published: T::Published,
}

impl<T: Publish> PublishedMutex<T> {
    pub fn new(value: T) -> Self {
        let published = T::Published::default();
        value.publish(&published);
        Self {
            value: Mutex::new(value),
            published,
        }
    }

    pub fn lock(&self) -> LockResult<PublishingGuard<'_, T>> {
        let guard = |value| PublishingGuard {
            value,
            published: &self.published,
        };
        self.value
            .lock()
            .map(guard)
            .map_err(|error| PoisonError::new(guard(error.into_inner())))
    }

    /// The part as the last guard left it.
    pub const fn published(&self) -> &T::Published {
        &self.published
    }
}

pub struct PublishingGuard<'a, T: Publish> {
    value: MutexGuard<'a, T>,
    published: &'a T::Published,
}

impl<T: Publish> Deref for PublishingGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: Publish> DerefMut for PublishingGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T: Publish> Drop for PublishingGuard<'_, T> {
    fn drop(&mut self) {
        self.value.publish(self.published);
    }
}
