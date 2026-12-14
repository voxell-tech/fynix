//! One prop of a mounted element: what is written on the node, its
//! target value, and how the backend writes it.

use crate::backend::Backend;
use crate::mounted::Tick;
use crate::transition::{ActiveTween, Tween};

/// How one prop of an element is written onto its node. A type with
/// no value, named by the prop's `#[lenz(tag = ..)]`, so anything
/// that names the prop by its path can resolve how to write it.
pub trait Patch<B: Backend, P> {
    fn patch(world: &mut B::World, node: B::Node, value: &P);
}

/// What `#[elem(with = ..)]` runs: `make(value, theme)`. A function
/// so a closure written in the attribute has its argument types
/// inferred.
pub fn with_theme<P, T, Q>(
    make: impl FnOnce(P, &T) -> Q,
    value: P,
    theme: &T,
) -> Q {
    make(value, theme)
}

/// One prop's value as written, as last requested, and its animation
/// between the two.
pub struct Slot<P> {
    current: Option<P>,
    target: Option<P>,
    active_tween: Option<ActiveTween<P>>,
}

impl<P> Default for Slot<P> {
    fn default() -> Self {
        Self {
            current: None,
            target: None,
            active_tween: None,
        }
    }
}

impl<P: Clone + PartialEq> Slot<P> {
    /// What is written on the node. `None` before the first write.
    pub fn current(&self) -> Option<&P> {
        self.current.as_ref()
    }

    /// Sets the target to `target`: animated over `tween` from what
    /// is written now, or immediately when there is no tween, nothing
    /// written yet, or motion is reduced.
    pub fn set_target(
        &mut self,
        target: P,
        tween: Option<Tween<P>>,
        tick: Tick,
    ) {
        if self.target.as_ref() == Some(&target) {
            return;
        }
        self.active_tween = match (&self.current, tween) {
            (Some(shown), Some(tween))
                if !tick.reduced_motion
                    && !tween.curve.duration.is_zero() =>
            {
                Some(ActiveTween::new(shown.clone(), tween))
            }
            _ => None,
        };
        self.target = Some(target);
    }

    /// Advances by `tick`, and calls `write` with the value to show
    /// if it differs from what is written. Returns whether it is
    /// still animating.
    pub fn step(
        &mut self,
        tick: Tick,
        write: impl FnOnce(&P),
    ) -> bool {
        let Some(target) = &self.target else {
            return false;
        };
        if tick.reduced_motion {
            self.active_tween = None;
        }
        let next = match &mut self.active_tween {
            Some(run) => match run.advance(tick.delta, target) {
                Some(next) => next,
                None => {
                    self.active_tween = None;
                    target.clone()
                }
            },
            None => target.clone(),
        };
        if self.current.as_ref() != Some(&next) {
            write(&next);
            self.current = Some(next);
        }
        self.active_tween.is_some()
    }
}
