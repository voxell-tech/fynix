//! One prop of a mounted element: what is written on the node, its
//! target value, and how the backend writes it.

use alloc::boxed::Box;
use core::mem;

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

/// One prop's target value, and the value written before while the
/// target is pending.
pub struct Slot<P> {
    target: Target<P>,
    /// Boxed, as few props change at once.
    replaced: Option<Box<Replaced<P>>>,
}

#[derive(Default)]
enum Target<P> {
    #[default]
    Unset,
    Pending(P),
    Written(P),
}

struct Replaced<P> {
    /// What is written on the node.
    current: P,
    /// `None` when the target is written immediately.
    tween: Option<ActiveTween<P>>,
}

impl<P> Default for Slot<P> {
    fn default() -> Self {
        Self {
            target: Target::Unset,
            replaced: None,
        }
    }
}

impl<P: Clone + PartialEq> Slot<P> {
    /// What is written on the node. `None` before the first write.
    pub fn current(&self) -> Option<&P> {
        match (&self.replaced, &self.target) {
            (Some(replaced), _) => Some(&replaced.current),
            (None, Target::Written(value)) => Some(value),
            (None, Target::Unset | Target::Pending(_)) => None,
        }
    }

    /// Sets the target to `target`: animated over `tween` from what
    /// is written now, or immediately when there is no tween, nothing
    /// written yet, or motion is reduced. [`step`](Self::step) writes
    /// it.
    pub fn set_target(
        &mut self,
        target: P,
        tween: Option<Tween<P>>,
        tick: Tick,
    ) {
        if let Target::Pending(last) | Target::Written(last) =
            &self.target
            && *last == target
        {
            return;
        }
        let tween = tween.filter(|tween| {
            !tick.reduced_motion && !tween.curve.duration.is_zero()
        });
        let last =
            mem::replace(&mut self.target, Target::Pending(target));
        if let Target::Written(current) = last {
            self.replaced = Some(Box::new(Replaced {
                current,
                tween: None,
            }));
        }
        if let Some(replaced) = &mut self.replaced {
            replaced.tween = tween.map(|tween| {
                ActiveTween::new(replaced.current.clone(), tween)
            });
        }
    }

    /// Advances by `tick`, and calls `write` with the value to show
    /// if it differs from what is written. Returns whether it is
    /// still animating.
    pub fn step(
        &mut self,
        tick: Tick,
        write: impl FnOnce(&P),
    ) -> bool {
        let Target::Pending(target) = &self.target else {
            return false;
        };
        if !tick.reduced_motion
            && let Some(replaced) = &mut self.replaced
            && let Some(tween) = &mut replaced.tween
            && let Some(next) = tween.advance(tick.delta, target)
        {
            if next != replaced.current {
                write(&next);
                replaced.current = next;
            }
            return true;
        }
        if self.current() != Some(target) {
            write(target);
        }
        self.replaced = None;
        if let Target::Pending(target) = mem::take(&mut self.target) {
            self.target = Target::Written(target);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::*;
    use crate::transition::Curve;

    #[test]
    fn a_target_animates_from_what_is_written() {
        let tick = Tick {
            delta: Duration::from_secs(1),
            reduced_motion: false,
        };
        let tween = Tween {
            curve: Curve {
                duration: Duration::from_secs(2),
                ease: |at| at,
            },
            interp: |from: &f32, to, at| from + (to - from) * at,
        };
        let mut slot = Slot::default();
        slot.set_target(0.0, None, tick);
        slot.step(tick, |_| {});
        // Never written, as no step comes between.
        slot.set_target(10.0, None, tick);
        assert_eq!(slot.current(), Some(&0.0));
        slot.set_target(4.0, Some(tween), tick);
        assert!(slot.step(tick, |_| {}));
        assert_eq!(slot.current(), Some(&2.0));
        assert!(!slot.step(tick, |_| {}));
        assert_eq!(slot.current(), Some(&4.0));
    }
}
