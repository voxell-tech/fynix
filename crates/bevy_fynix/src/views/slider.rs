//! A track with a thumb that is dragged along it to choose a number.

use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::system::{Commands, Query};
use bevy::ecs::world::World;
use bevy::picking::events::{PointerDrag, PointerPress};
use bevy::picking::pointer::PointerButton;
use bevy::ui::{
    AlignItems, ComputedNode, PositionType, UiGlobalTransform,
    UiRect, Val, percent, px,
};
use bevy::window::SystemCursorIcon;

use crate::accessibility::{
    Action, Role, describe, on_action, requested_number,
};
use crate::cursor::EntityCursor;
use crate::prop::{Binding, Prop, Write, component};
use crate::tokens::{SpacingTokens, SurfaceTokens};
use crate::views::frame::{Frame, FrameProps, frame};
use crate::{Bevy, Cx, Styled, View};

/// A [`Frame`] that is a track, with a groove along it filled up to
/// a thumb positioned at the value.
pub struct Slider {
    pub frame: Frame,
    value: Prop<f32>,
    range: (f32, f32),
    on_change: Write<f32>,
}

/// A [`Slider`] showing `value`, from 0 to 1 unless
/// [`range`](Slider::range) overrides it. It never moves itself: a
/// press on the track or a drag along it writes the value under the
/// pointer, and a bound `value` tracks what that writes to the
/// world. The thumb is under the pointer for as long as it is held.
pub fn slider(value: Binding<f32>) -> Slider {
    Slider {
        frame: Frame::unset(),
        value: value.value,
        range: (0.0, 1.0),
        on_change: value.write,
    }
}

impl Slider {
    /// This, from `min` at the left end to `max` at the right.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.range = (min, max);
        self
    }
}

impl FrameProps for Slider {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// On a [`Slider`]'s node: its ends, how wide its thumb is and what
/// runs when it is slid.
#[derive(Component)]
struct SliderConfig {
    range: (f32, f32),
    thumb: f32,
    on_change: Option<Write<f32>>,
}

/// On a [`Slider`]'s node: how far along its value is, from 0 to 1.
#[derive(Component, Clone, Copy, PartialEq)]
struct NormalizedValue(f32);

/// How far along a track `width`, whose left edge is at `left`, the
/// middle of a thumb `thumb` wide is when it is at `x`.
fn normalized_at(x: f32, left: f32, width: f32, thumb: f32) -> f32 {
    let usable_width = (width - thumb).max(1.0);
    ((x - left - thumb / 2.0) / usable_width).clamp(0.0, 1.0)
}

/// Calls the `on_change` of the slider `node` with the value under a
/// pointer at `x`, in the window's logical pixels.
fn slide_to(
    node: Entity,
    x: f32,
    tracks: &Query<(
        &SliderConfig,
        &ComputedNode,
        &UiGlobalTransform,
    )>,
    commands: &mut Commands,
) {
    let Ok((slides, computed, at)) = tracks.get(node) else {
        return;
    };
    let scale = computed.inverse_scale_factor();
    let (_, _, centre) = at.to_scale_angle_translation();
    let width = computed.size().x * scale;
    let left = centre.x * scale - width / 2.0;
    let (min, max) = slides.range;
    let value = min
        + (max - min) * normalized_at(x, left, width, slides.thumb);
    commands
        .queue(move |world: &mut World| write(world, node, value));
}

/// Calls the `on_change` of the slider `node` with `value`.
fn write(world: &mut World, node: Entity, value: f32) {
    let Some(handler) = world
        .get_mut::<SliderConfig>(node)
        .and_then(|mut slides| slides.on_change.take())
    else {
        return;
    };
    handler(world, value);
    if let Some(mut slides) = world.get_mut::<SliderConfig>(node) {
        slides.on_change = Some(handler);
    }
}

/// How many steps it takes from one end of a slider to the other.
const STEPS: f32 = 20.0;

/// Describes the slider `node` and has it answer a new value and a
/// step either way.
fn make_accessible(
    world: &mut World,
    node: Entity,
    (min, max): (f32, f32),
) {
    describe(world, node, |described| {
        described.set_role(Role::Slider);
        described.set_min_numeric_value(f64::from(min.min(max)));
        described.set_max_numeric_value(f64::from(min.max(max)));
        let step = (max - min).abs() / STEPS;
        described.set_numeric_value_step(f64::from(step));
    });
    let clamp =
        move |value: f32| value.clamp(min.min(max), min.max(max));
    on_action(
        world,
        node,
        Action::SetValue,
        Box::new(move |world, node, data| {
            let value = requested_number(data)? as f32;
            if clamp(value) != value {
                return Err(format!(
                    "{value} is not from {min} to {max}"
                ));
            }
            write(world, node, value);
            Ok(())
        }),
    );
    // Where the value increases to, along the track.
    let up = if max < min { -1.0 } else { 1.0 };
    for (action, steps) in
        [(Action::Increment, up), (Action::Decrement, -up)]
    {
        on_action(
            world,
            node,
            action,
            Box::new(move |world, node, _| {
                let along = world
                    .get::<NormalizedValue>(node)
                    .map_or(0.0, |along| along.0);
                let along = along + steps / STEPS;
                write(world, node, clamp(min + (max - min) * along));
                Ok(())
            }),
        );
    }
}

fn on_press(
    mut press: On<PointerPress>,
    tracks: Query<(&SliderConfig, &ComputedNode, &UiGlobalTransform)>,
    mut commands: Commands,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    press.propagate(false);
    let x = press.pointer.position.x;
    slide_to(press.event_target(), x, &tracks, &mut commands);
}

fn on_drag(
    mut drag: On<PointerDrag>,
    tracks: Query<(&SliderConfig, &ComputedNode, &UiGlobalTransform)>,
    mut commands: Commands,
) {
    if drag.button != PointerButton::Primary {
        return;
    }
    drag.propagate(false);
    let x = drag.pointer.position.x;
    slide_to(drag.event_target(), x, &tracks, &mut commands);
}

/// A slider's defaults, for its root frame alone.
fn defaults<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + 'static,
{
    cx.set::<Frame>(|frame, theme: &T| {
        frame
            .width(px(theme.row_height() * 6.0))
            .height(px(theme.row_height()))
            .shrink(0.0)
            .align(AlignItems::Center)
    });
}

impl<T> View<Bevy, T> for Slider
where
    T: SurfaceTokens + SpacingTokens + Send + Sync + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let theme = cx.theme();
        let row = theme.row_height();
        let groove = (row / 7.0).round().max(2.0);
        let thumb = ((row * 0.36).round(), (row * 0.64).round());
        let (groove_fill, accent, border_color) =
            (theme.slider_track(), theme.accent(), theme.edge());
        let (min, max) = self.range;
        // Signed, so a range that decreases from left to right fills
        // the same way a press on it maps to a value.
        let span = max - min;
        cx.scope(|cx| {
            cx.defaults(|cx| cx.root(defaults));
            let node = cx.build(self.frame);
            cx.world
                .entity_mut(node)
                .insert((
                    SliderConfig {
                        range: self.range,
                        thumb: thumb.0,
                        on_change: Some(self.on_change),
                    },
                    NormalizedValue(0.0),
                    EntityCursor(SystemCursorIcon::Pointer),
                ))
                .observe(on_press)
                .observe(on_drag);
            make_accessible(cx.world, node, self.range);
            cx.effect(
                node,
                self.value,
                move |world, node, &value| {
                    describe(world, node, |described| {
                        described.set_numeric_value(f64::from(value));
                    });
                    let to = NormalizedValue(if span == 0.0 {
                        0.0
                    } else {
                        ((value - min) / span).clamp(0.0, 1.0)
                    });
                    if let Ok(mut entity) = world.get_entity_mut(node)
                        && entity.get::<NormalizedValue>()
                            != Some(&to)
                    {
                        entity.insert(to);
                    }
                },
            );
            let fill_percent =
                move |along: Option<&NormalizedValue>| {
                    along.map_or(0.0, |along| along.0) * 100.0
                };
            let centered_top =
                move |height: f32| px((row - height) / 2.0);
            cx.under(node, |cx| {
                cx.build(
                    frame()
                        .width(percent(100.0))
                        .height(px(groove))
                        .radius(groove / 2.0)
                        .fill(groove_fill)
                        .border(1.0)
                        .border_color(border_color),
                );
                cx.build(
                    frame()
                        .position(PositionType::Absolute)
                        .inset(UiRect {
                            left: px(0.0),
                            top: centered_top(groove),
                            ..UiRect::all(Val::Auto)
                        })
                        .width(component::<NormalizedValue, _>(
                            node,
                            move |along| percent(fill_percent(along)),
                        ))
                        .height(px(groove))
                        .radius(groove / 2.0)
                        .fill(accent),
                );
                // The thumb travels the track less its own width.
                let thumb_track = cx.build(
                    frame().position(PositionType::Absolute).inset(
                        UiRect {
                            right: px(thumb.0),
                            ..UiRect::all(px(0.0))
                        },
                    ),
                );
                cx.under(thumb_track, |cx| {
                    cx.build(
                        frame()
                            .position(PositionType::Absolute)
                            .inset(component::<NormalizedValue, _>(
                                node,
                                move |along| UiRect {
                                    left: percent(fill_percent(
                                        along,
                                    )),
                                    top: centered_top(thumb.1),
                                    ..UiRect::all(Val::Auto)
                                },
                            ))
                            .width(px(thumb.0))
                            .height(px(thumb.1))
                            .radius(2.0)
                            .fill(accent),
                    );
                });
            });
            node
        })
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::resource::Resource;
    use bevy::math::Vec2;
    use lenz::Lenz;

    use super::*;
    use crate::accessibility::perform;
    use crate::tests::{self, Plain};
    use crate::{bind_resource, mount};

    #[derive(Resource, Lenz)]
    struct Level(f32);

    /// A slider bound to [`Level`], laid out 160 wide from 100.
    fn mounted(app: &mut App, range: (f32, f32)) -> Entity {
        let node = mount::<Plain>(
            app.world_mut(),
            slider(bind_resource(Level::cursor()._0()))
                .range(range.0, range.1),
        );
        app.world_mut().entity_mut(node).insert((
            ComputedNode {
                size: Vec2::new(160.0, 28.0),
                inverse_scale_factor: 1.0,
                ..ComputedNode::default()
            },
            UiGlobalTransform::from_xy(180.0, 14.0),
        ));
        node
    }

    fn press(app: &mut App, node: Entity, x: f32) -> f32 {
        tests::pointer_press(
            app,
            node,
            PointerButton::Primary,
            Vec2::new(x, 14.0),
        );
        app.update();
        app.world().resource::<Level>().0
    }

    #[test]
    fn a_press_requests_the_value_under_the_pointer() {
        let mut app = tests::app();
        app.insert_resource(Level(0.25));
        let node = mounted(&mut app, (0.0, 1.0));
        let thumb =
            app.world().get::<SliderConfig>(node).unwrap().thumb;

        // The middle of the track is half, wherever it was before.
        assert_eq!(press(&mut app, node, 180.0), 0.5);
        assert_eq!(
            app.world().get::<NormalizedValue>(node).unwrap().0,
            0.5
        );
        // The thumb's middle is half its width in from either end.
        assert_eq!(press(&mut app, node, 100.0 + thumb / 2.0), 0.0);
        assert_eq!(press(&mut app, node, 260.0 - thumb / 2.0), 1.0);
    }

    #[test]
    fn its_ends_are_those_of_its_range() {
        let mut app = tests::app();
        app.insert_resource(Level(15.0));
        let node = mounted(&mut app, (10.0, 20.0));
        app.update();

        assert_eq!(
            app.world().get::<NormalizedValue>(node).unwrap().0,
            0.5
        );
        assert_eq!(press(&mut app, node, 900.0), 20.0);
        assert_eq!(press(&mut app, node, 0.0), 10.0);
    }

    #[test]
    fn a_decreasing_range_fills_up_to_its_value() {
        let mut app = tests::app();
        app.insert_resource(Level(0.75));
        let node = mounted(&mut app, (1.0, 0.0));
        app.update();

        assert_eq!(
            app.world().get::<NormalizedValue>(node).unwrap().0,
            0.25
        );
        assert_eq!(press(&mut app, node, 900.0), 0.0);
        assert_eq!(
            app.world().get::<NormalizedValue>(node).unwrap().0,
            1.0
        );
        // An increment still increases it.
        let up = Action::Increment;
        perform(app.world_mut(), node, up, None).unwrap();
        let level = app.world().resource::<Level>().0;
        assert!((level - 0.05).abs() < 1e-6, "{level}");
    }
}
