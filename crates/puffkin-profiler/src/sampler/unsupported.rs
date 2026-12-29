use super::{Stack, ThreadRef};
use crate::capture::Permit;

pub const IS_SUPPORTED: bool = false;

pub struct Sampler;

#[expect(
    clippy::unused_self,
    clippy::needless_pass_by_ref_mut,
    reason = "the same signatures as the real sampler"
)]
impl Sampler {
    pub const fn new(_: &Permit) -> Option<Self> {
        None
    }

    pub const fn refresh_threads(&mut self) {}

    pub fn sample(&mut self, _: impl FnMut(ThreadRef<'_>, Stack<'_>)) {}
}
