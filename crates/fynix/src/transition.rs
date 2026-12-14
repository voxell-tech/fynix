//! How an element's written values transition to new ones.

use core::time::Duration;

use motiongfx_interp::ease::EaseFn;
use motiongfx_interp::interpolation::InterpFn;

/// How long a value transitions, and how its progress eases. A theme
/// defines one for each kind of movement it names, and a transition
/// or a presence selects one from it.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    pub duration: Duration,
    pub ease: EaseFn,
}

/// How a prop's value `S` transitions: over `curve`, interpolated by
/// `interp`.
pub struct Tween<S> {
    pub curve: Curve,
    pub interp: InterpFn<S>,
}

impl<S> Clone for Tween<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Tween<S> {}

/// One tween in progress, from the value at its start.
pub(crate) struct ActiveTween<S> {
    from: S,
    elapsed: Duration,
    tween: Tween<S>,
}

impl<S> ActiveTween<S> {
    pub(crate) fn new(from: S, tween: Tween<S>) -> Self {
        Self {
            from,
            elapsed: Duration::ZERO,
            tween,
        }
    }

    /// The value `delta` later, interpolated towards `to`. `None`
    /// once it has reached `to`.
    pub(crate) fn advance(
        &mut self,
        delta: Duration,
        to: &S,
    ) -> Option<S> {
        self.elapsed += delta;
        let duration = self.tween.curve.duration;
        if self.elapsed >= duration {
            return None;
        }
        let progress =
            self.elapsed.as_secs_f32() / duration.as_secs_f32();
        let eased = (self.tween.curve.ease)(progress);
        Some((self.tween.interp)(&self.from, to, eased))
    }
}
