//! A place where a task waits for one value

use std::{
    future::poll_fn,
    sync::Mutex,
    task::{Context, Poll, Waker},
};

use crate::registry::lock;

pub struct Slot<T>(Mutex<State<T>>);

enum State<T> {
    Waiting(Option<Waker>),
    /// The value is gone once it was taken
    Over(Option<T>),
}

impl<T> Slot<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(State::Waiting(None)))
    }

    /// The first value counts
    pub fn fill(&self, value: T) {
        let waker = match &mut *lock(&self.0) {
            State::Over(_) => return,
            State::Waiting(waker) => waker.take(),
        };
        *lock(&self.0) = State::Over(Some(value));
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub fn poll(&self, context: &Context<'_>) -> Poll<T> {
        match &mut *lock(&self.0) {
            State::Waiting(waker) => {
                *waker = Some(context.waker().clone());
                Poll::Pending
            }
            State::Over(value) => value.take().map_or(Poll::Pending, Poll::Ready),
        }
    }

    pub async fn wait(&self) -> T {
        poll_fn(|context| self.poll(context)).await
    }
}
