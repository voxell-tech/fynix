//! Wheel scrolling that eases, and a finger dragging an area along.
//!
//! A wheel turns in notches, each a jump of many pixels, so a notch
//! sets the area's target position and it eases there. A trackpad
//! already reports small steps with momentum of its own, and those
//! are followed as they come.
//!
//! An area's bars are styled by [`ScrollbarStyle`], and its ends fade
//! where there is more, unless the area has [`NoEdgeFade`].

mod bar;
mod edges;

use core::time::Duration;

pub use bar::{OwnScrollbar, ScrollbarStyle, ScrollbarVisibility};
use bevy::app::{App, Update};
use bevy::ecs::component::Component;
use bevy::ecs::observer::On;
use bevy::ecs::query::With;
use bevy::ecs::resource::Resource;
use bevy::ecs::system::{Commands, Query, Res, ResMut};
use bevy::input::mouse::{MouseScrollPixelsPerLine, MouseScrollUnit};
use bevy::math::{BVec2, Rect, Vec2};
use bevy::picking::events::{
    PointerCancel, PointerDrag, PointerDragEnd, PointerScroll,
};
use bevy::picking::pointer::{PointerButton, PointerId};
use bevy::time::Time;
use bevy::ui::{
    ComputedNode, Node, OverflowAxis, Pressed, ScrollPosition,
    UiScale,
};
use bevy::ui_widgets::Button;
pub use edges::{EdgeFade, NoEdgeFade};

use crate::transition::ReducedMotion;

pub(crate) fn plugin(app: &mut App) {
    // Kept as the input plugin set it, if that plugin inserted it
    // first.
    app.add_plugins((bar::plugin, edges::plugin))
        .init_resource::<ScrollMotion>()
        .init_resource::<MouseScrollPixelsPerLine>()
        .add_observer(on_scroll)
        .init_resource::<TouchDrags>()
        .add_observer(on_touch_drag)
        .add_observer(on_touch_drag_end)
        .add_observer(on_touch_cancel)
        .add_systems(Update, ease);
}

/// How fast a scroll area converges on the position a wheel set.
#[derive(Resource, Clone, Copy, Debug)]
pub struct ScrollMotion {
    /// The time it takes to cover most of the distance.
    pub time_constant: Duration,
}

impl Default for ScrollMotion {
    fn default() -> Self {
        Self {
            time_constant: Duration::from_millis(60),
        }
    }
}

/// How far a wheel event turned, in pixels, and whether it came in
/// notches, each `per_line` pixels.
pub fn wheel_delta(
    scroll: &PointerScroll,
    per_line: MouseScrollPixelsPerLine,
) -> (Vec2, bool) {
    let delta = Vec2::new(scroll.x, scroll.y);
    match scroll.unit {
        MouseScrollUnit::Line => (delta * per_line, true),
        MouseScrollUnit::Pixel => (delta, false),
    }
}

/// A node the wheel scrolls, and its easing target, if any.
#[derive(Component, Clone, Copy, Debug, Default)]
#[require(ScrollPosition, EdgeFade)]
pub struct ScrollGoal(Option<EaseTarget>);

/// The target a notched wheel is easing to. An axis the wheel
/// scrolled to the end keeps the end as its target as the content
/// grows, so a wheel fling to the bottom of a list that is still
/// filling ends at the bottom and not where the bottom was.
#[derive(Clone, Copy, Debug)]
struct EaseTarget {
    to: Vec2,
    to_end: BVec2,
}

impl EaseTarget {
    /// The position the ease measures the remaining distance from,
    /// and its target now that the content overflows by `overflow`.
    /// An axis targeting its end measures from the end as it was and
    /// targets the end as it is, so content that grows during the
    /// ease never widens the gap.
    fn ends_for(&self, overflow: Vec2) -> (Vec2, Vec2) {
        let from =
            Vec2::select(self.to_end, self.to, self.to.min(overflow));
        (from, Vec2::select(self.to_end, overflow, from))
    }
}

impl ScrollGoal {
    /// Scrolls on by `delta`, no further than `max`: eased from
    /// the current target when `notched`, so quick notches
    /// accumulate, and immediately otherwise.
    pub fn scroll_by(
        &mut self,
        position: &mut ScrollPosition,
        delta: Vec2,
        max: Vec2,
        notched: bool,
    ) {
        let to = (self.target_position(position) + delta)
            .clamp(Vec2::ZERO, max);
        if notched {
            let was = self.0.map_or(BVec2::FALSE, |goal| goal.to_end);
            let reaches = delta.cmpgt(Vec2::ZERO) & to.cmpge(max);
            self.0 = Some(EaseTarget {
                to,
                to_end: reaches | (was & delta.cmpeq(Vec2::ZERO)),
            });
        } else {
            self.0 = None;
            **position = to;
        }
    }

    /// How far the area has to scroll from its final position to show
    /// all of `part`, a rect of its content, in a view of the size
    /// `view`, or the start of a `part` that does not fit.
    pub(crate) fn offset_to(
        &self,
        position: &ScrollPosition,
        part: Rect,
        view: Vec2,
    ) -> Vec2 {
        let at = self.target_position(position);
        let past_end = (part.max - at - view).max(Vec2::ZERO);
        past_end.min(part.min - at)
    }

    /// Keeps the target of an ease in progress where it is, also if
    /// that was the end and the content or the view changes its size.
    pub(crate) fn leave_end(&mut self) {
        if let Some(target) = &mut self.0 {
            target.to_end = BVec2::FALSE;
        }
    }

    /// Scrolls by `delta` immediately, and shifts the target of an
    /// ease in progress by the same amount, so content that shifted
    /// under the view is still eased to the position the wheel set. A
    /// view that moves its content to keep a row fixed calls this
    /// instead of setting the position.
    pub(crate) fn shift(
        &mut self,
        position: &mut ScrollPosition,
        delta: Vec2,
    ) {
        **position += delta;
        if let Some(goal) = &mut self.0 {
            goal.to += delta;
        }
    }

    /// The area's final position: its target, or its current
    /// position.
    pub(crate) fn target_position(
        &self,
        position: &ScrollPosition,
    ) -> Vec2 {
        self.0.map_or(**position, |goal| goal.to)
    }
}

/// How far the content of a node overflows its visible area, which
/// excludes any space reserved for bars.
pub(crate) fn overflow(computed: &ComputedNode) -> Vec2 {
    let visible = computed.size() - computed.scrollbar_size;
    ((computed.content_size() - visible)
        * computed.inverse_scale_factor())
    .max(Vec2::ZERO)
}

fn on_scroll(
    mut scroll: On<PointerScroll>,
    mut areas: Query<(
        &Node,
        &ComputedNode,
        &mut ScrollPosition,
        &mut ScrollGoal,
    )>,
    per_line: Res<MouseScrollPixelsPerLine>,
) {
    let Ok((node, computed, mut position, mut goal)) =
        areas.get_mut(scroll.entity)
    else {
        return;
    };
    let (raw_delta, notched) = wheel_delta(&scroll, *per_line);
    let scrolls = |axis| axis == OverflowAxis::Scroll;
    let delta = Vec2::new(
        if scrolls(node.overflow.x) {
            -raw_delta.x
        } else {
            0.0
        },
        if scrolls(node.overflow.y) {
            -raw_delta.y
        } else {
            0.0
        },
    );
    // A wheel event that does not move this area, turned the other
    // way or past its end, propagates to an enclosing area.
    let before = goal.target_position(&position);
    goal.scroll_by(&mut position, delta, overflow(computed), notched);
    if goal.target_position(&position) != before {
        scroll.propagate(false);
    }
}

/// How far a touch moves, in logical pixels, before it is a drag and
/// not a tap: a tap moves by a few pixels between touch down and
/// touch up.
const TOUCH_SLOP: f32 = 10.0;

/// The touch pointers whose drag has passed [`TOUCH_SLOP`], until the
/// drag ends or is cancelled.
#[derive(Resource, Default)]
struct TouchDrags(Vec<PointerId>);

/// A finger dragging over a scroll area scrolls it, as a wheel would.
/// A button under it is released without activating: a press that
/// became a drag is not a tap.
fn on_touch_drag(
    mut drag: On<PointerDrag>,
    mut commands: Commands,
    mut dragging: ResMut<TouchDrags>,
    ui_scale: Option<Res<UiScale>>,
    pressed: Query<(), (With<Button>, With<Pressed>)>,
    mut areas: Query<(
        &Node,
        &ComputedNode,
        &mut ScrollPosition,
        &mut ScrollGoal,
    )>,
) {
    let id = drag.pointer.id;
    if !id.is_touch() || drag.button != PointerButton::Primary {
        return;
    }
    if !dragging.0.contains(&id) {
        if drag.distance.length() <= TOUCH_SLOP {
            return;
        }
        dragging.0.push(id);
    }
    if pressed.contains(drag.entity) {
        // Bevy's marker suppresses the activation, fynix's the
        // pressed look.
        commands
            .entity(drag.entity)
            .remove::<(Pressed, crate::state::Pressed)>();
    }
    let Ok((node, computed, mut position, mut goal)) =
        areas.get_mut(drag.entity)
    else {
        return;
    };
    // The pointer moves in logical pixels, the scroll position in UI
    // units.
    let scale = ui_scale.map_or(1.0, |scale| scale.0);
    let scrolls = |axis| axis == OverflowAxis::Scroll;
    let delta = Vec2::new(
        if scrolls(node.overflow.x) {
            -drag.delta.x
        } else {
            0.0
        },
        if scrolls(node.overflow.y) {
            -drag.delta.y
        } else {
            0.0
        },
    ) / scale;
    // A touch drag cancels a wheel ease in progress and scrolls from
    // the current position.
    goal.0 = None;
    // A delta this area cannot scroll, reversed or past its end,
    // propagates to an enclosing area.
    let before = goal.target_position(&position);
    goal.scroll_by(&mut position, delta, overflow(computed), false);
    if goal.target_position(&position) != before {
        drag.propagate(false);
    }
}

fn on_touch_drag_end(
    end: On<PointerDragEnd>,
    mut dragging: ResMut<TouchDrags>,
) {
    dragging.0.retain(|id| *id != end.pointer.id);
}

fn on_touch_cancel(
    cancel: On<PointerCancel>,
    mut dragging: ResMut<TouchDrags>,
) {
    dragging.0.retain(|id| *id != cancel.pointer.id);
}

pub(crate) fn ease(
    time: Res<Time>,
    motion: Res<ScrollMotion>,
    reduced: Res<ReducedMotion>,
    mut areas: Query<(
        &ComputedNode,
        &mut ScrollPosition,
        &mut ScrollGoal,
    )>,
) {
    let time_constant = motion.time_constant.as_secs_f32();
    let step_fraction = if reduced.0 || time_constant <= 0.0 {
        1.0
    } else {
        1.0 - (-time.delta_secs() / time_constant).exp()
    };
    for (computed, mut position, mut goal) in &mut areas {
        let Some(target) = &mut goal.0 else {
            continue;
        };
        let (from, to) = target.ends_for(overflow(computed));
        let remaining = from - **position;
        if remaining.abs().max_element() < 0.5 || step_fraction >= 1.0
        {
            **position = to;
            goal.0 = None;
        } else {
            **position += to - from + remaining * step_fraction;
            target.to = Vec2::select(target.to_end, to, target.to);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::ecs::entity::Entity;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{Location, PointerId};
    use bevy::ui::Overflow;

    use super::*;
    use crate::tests;

    /// A wheel turned `by` in notches over content 1,000 px tall in
    /// an area 100 px square.
    fn wheel_scrolled(by: f32) -> (ScrollPosition, ScrollGoal) {
        let mut position = ScrollPosition::default();
        let mut goal = ScrollGoal::default();
        goal.scroll_by(
            &mut position,
            Vec2::Y * by,
            Vec2::Y * 900.0,
            true,
        );
        (position, goal)
    }

    fn area(
        app: &mut App,
        (position, goal): (ScrollPosition, ScrollGoal),
    ) -> Entity {
        let computed = ComputedNode {
            size: Vec2::splat(100.0),
            content_size: Vec2::new(100.0, 1_000.0),
            ..ComputedNode::default()
        };
        app.world_mut()
            .spawn((Node::default(), computed, position, goal))
            .id()
    }

    fn grow(app: &mut App, area: Entity, by: f32) {
        app.world_mut()
            .get_mut::<ComputedNode>(area)
            .unwrap()
            .content_size
            .y += by;
    }

    fn at(app: &App, area: Entity) -> f32 {
        app.world().get::<ScrollPosition>(area).unwrap().y
    }

    #[test]
    fn an_ease_ends_offset_by_the_content_shift() {
        let mut app = tests::app();
        let (mut position, mut goal) = wheel_scrolled(100.0);
        goal.shift(&mut position, Vec2::Y * 40.0);
        let area = area(&mut app, (position, goal));

        for _ in 0..60 {
            app.update();
        }
        assert_eq!(at(&app, area), 140.0);
    }

    #[test]
    fn an_ease_short_of_the_end_ends_at_the_wheel_target() {
        let mut app = tests::app();
        let still = area(&mut app, wheel_scrolled(100.0));
        let growing = area(&mut app, wheel_scrolled(100.0));

        for frame in 1..=60 {
            grow(&mut app, growing, 50.0);
            app.update();
            assert_eq!(
                at(&app, growing),
                at(&app, still),
                "frame {frame}"
            );
        }
        assert_eq!(at(&app, growing), 100.0);
    }

    #[test]
    fn a_fling_to_the_end_reaches_the_end_of_content_that_grows() {
        let mut app = tests::app();
        let area = area(&mut app, wheel_scrolled(2_000.0));

        for _ in 0..5 {
            grow(&mut app, area, 50.0);
            app.update();
        }
        for _ in 0..60 {
            app.update();
        }
        assert_eq!(at(&app, area), 900.0 + 5.0 * 50.0);
    }

    /// Drags `pointer` over `area` by `delta`, `distance` from where
    /// it went down, as picking reports it.
    fn drag(
        app: &mut App,
        area: Entity,
        pointer: PointerId,
        distance: f32,
        delta: f32,
    ) {
        let location = Location {
            target: NormalizedRenderTarget::None {
                width: 800,
                height: 600,
            },
            position: Vec2::ZERO,
        };
        app.world_mut().trigger(PointerDrag {
            entity: area,
            pointer: Pointer::new(pointer, location),
            button: PointerButton::Primary,
            distance: Vec2::Y * distance,
            delta: Vec2::Y * delta,
        });
    }

    #[test]
    fn a_finger_dragged_up_scrolls_the_area_down() {
        let mut app = tests::app();
        let area = area(&mut app, wheel_scrolled(0.0));
        app.world_mut().get_mut::<Node>(area).unwrap().overflow =
            Overflow::scroll_y();

        drag(&mut app, area, PointerId::Touch(0), -5.0, -5.0);
        assert_eq!(at(&app, area), 0.0, "a tap's shake");
        drag(&mut app, area, PointerId::Mouse, -40.0, -30.0);
        assert_eq!(at(&app, area), 0.0, "a mouse drags no area");
        drag(&mut app, area, PointerId::Touch(0), -40.0, -30.0);
        assert_eq!(at(&app, area), 30.0);
        drag(&mut app, area, PointerId::Touch(0), -5.0, 35.0);
        assert_eq!(at(&app, area), 0.0, "back within the slop");
    }

    #[test]
    fn a_touch_drag_cancels_a_wheel_ease_at_the_current_position() {
        let mut app = tests::app();
        let area = area(&mut app, wheel_scrolled(400.0));
        app.world_mut().get_mut::<Node>(area).unwrap().overflow =
            Overflow::scroll_y();
        app.world_mut().get_mut::<ScrollPosition>(area).unwrap().y =
            100.0;

        drag(&mut app, area, PointerId::Touch(0), -20.0, -20.0);

        assert_eq!(at(&app, area), 120.0);
    }

    #[test]
    fn a_wheel_turns_without_the_input_plugin() {
        let mut app = tests::app();
        let node = app.world_mut().spawn_empty().id();
        tests::wheel(&mut app, node, 1.0);
        app.update();
    }
}
