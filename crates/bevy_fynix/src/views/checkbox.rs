//! A small box that shows a mark while checked.

use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::system::Commands;
use bevy::ecs::world::World;
use bevy::ui::{AlignItems, Checked, Display, JustifyContent, px};
use bevy::ui_widgets::{Checkbox as CheckboxBehavior, ValueChange};
use bevy::window::SystemCursorIcon;

use crate::accessibility::{
    Action, Role, Toggled, describe, on_action,
};
use crate::cursor::EntityCursor;
use crate::prop::{Binding, Prop, Write, component};
use crate::state::{Hovered, State};
use crate::tokens::{MotionTokens, SpacingTokens, SurfaceTokens};
use crate::views::frame::{Frame, FrameProps, frame};
use crate::{Bevy, Cx, Styled, View};

/// A [`Frame`] on [`bevy::ui_widgets::Checkbox`], with a mark in it
/// shown while the node has [`Checked`].
pub struct Checkbox {
    pub frame: Frame,
    checked: Prop<bool>,
    on_change: Write<bool>,
}

/// A [`Checkbox`] showing `checked`. It never toggles itself: a
/// click or key press writes the requested state, and a bound
/// `checked` follows what that writes to the world.
pub fn checkbox(checked: Binding<bool>) -> Checkbox {
    Checkbox {
        frame: Frame::unset(),
        checked: checked.value,
        on_change: checked.write,
    }
}

impl FrameProps for Checkbox {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// On a [`Checkbox`]'s node: what runs when it is activated.
#[derive(Component)]
struct ChangeHandler(Write<bool>);

/// The length of a side of the box.
fn side<T: SpacingTokens>(theme: &T) -> f32 {
    theme.row_height() * 0.8
}

/// A checkbox's defaults, for its root frame alone.
fn defaults<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    cx.set::<Frame>(|frame, theme: &T| {
        frame
            .width(px(side(theme)))
            .height(px(side(theme)))
            .shrink(0.0)
            .radius(theme.radius())
            .fill(theme.fill())
            .justify(JustifyContent::Center)
            .align(AlignItems::Center)
    });
    cx.when::<State<Hovered>>(|cx| {
        cx.set::<Frame>(|frame, theme: &T| frame.fill(theme.hover()));
    });
    cx.transition(T::interact);
}

fn changed(change: On<ValueChange<bool>>, mut commands: Commands) {
    let node = change.event_target();
    let value = change.value;
    commands
        .queue(move |world: &mut World| write(world, node, value));
}

/// Runs the handler of the checkbox `node` with the state `value`.
fn write(world: &mut World, node: Entity, value: bool) {
    let Some(ChangeHandler(handler)) = world
        .get_entity_mut(node)
        .ok()
        .and_then(|mut entity| entity.take::<ChangeHandler>())
    else {
        return;
    };
    handler(world, value);
    if let Ok(mut entity) = world.get_entity_mut(node) {
        entity.insert(ChangeHandler(handler));
    }
}

impl<T> View<Bevy, T> for Checkbox
where
    T: SurfaceTokens
        + SpacingTokens
        + MotionTokens
        + Send
        + Sync
        + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let theme = cx.theme();
        let mark = side(theme) / 2.0;
        let (accent, radius) = (theme.accent(), theme.radius() / 2.0);
        cx.scope(|cx| {
            cx.defaults(|cx| cx.root(defaults));
            let node = cx.build(self.frame);
            cx.world
                .entity_mut(node)
                .insert((
                    CheckboxBehavior,
                    EntityCursor(SystemCursorIcon::Pointer),
                    ChangeHandler(self.on_change),
                ))
                .observe(changed);
            on_action(
                cx.world,
                node,
                Action::Click,
                Box::new(|world, node, _| {
                    let checked =
                        world.get::<Checked>(node).is_some();
                    write(world, node, !checked);
                    Ok(())
                }),
            );
            describe(cx.world, node, |described| {
                described.set_role(Role::CheckBox);
            });
            cx.effect(node, self.checked, |world, node, &checked| {
                describe(world, node, |described| {
                    described.set_toggled(Toggled::from(checked));
                });
                let Ok(mut entity) = world.get_entity_mut(node)
                else {
                    return;
                };
                if checked {
                    if !entity.contains::<Checked>() {
                        entity.insert(Checked);
                    }
                } else {
                    entity.remove::<Checked>();
                }
            });
            cx.under(node, |cx| {
                cx.build(
                    frame()
                        .width(px(mark))
                        .height(px(mark))
                        .radius(radius)
                        .fill(accent)
                        .display(component::<Checked, _>(
                            node,
                            |checked| match checked {
                                Some(_) => Display::Flex,
                                None => Display::None,
                            },
                        )),
                );
            });
            node
        })
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use bevy::app::App;
    use bevy::color::Color;
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::resource::Resource;
    use bevy::ui::Node;
    use lenz::Lenz;

    use super::*;
    use crate::tests::{self, Plain};
    use crate::{bind_resource, mount};

    const ACCENT: Color = Color::srgb(0.9, 0.5, 0.1);

    /// The state the app stores for the box.
    #[derive(Resource, Lenz)]
    struct Flag(bool);

    /// The states the box requested, in order.
    #[derive(Resource, Default)]
    struct Requested(Vec<bool>);

    fn app() -> App {
        let mut app = tests::app_with(Plain {
            radius: 4.0,
            duration: Duration::ZERO,
            accent: Some(ACCENT),
            ..Plain::default()
        });
        app.insert_resource(Flag(false))
            .init_resource::<Requested>();
        app
    }

    fn mark(app: &App, node: Entity) -> Entity {
        app.world().get::<Children>(node).unwrap()[0]
    }

    fn shown(app: &App, node: Entity) -> bool {
        let mark = mark(app, node);
        app.world().get::<Node>(mark).unwrap().display
            != Display::None
    }

    fn checked(app: &App, node: Entity) -> bool {
        app.world().get::<Checked>(node).is_some()
    }

    fn request(app: &mut App, node: Entity, value: bool) {
        app.world_mut().trigger(ValueChange {
            source: node,
            value,
            is_final: true,
        });
        app.update();
    }

    #[test]
    fn a_bound_value_decides_whether_it_is_checked_and_marked() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            checkbox(bind_resource(Flag::cursor()._0())),
        );
        assert!(!checked(&app, node));
        assert!(!shown(&app, node));

        app.world_mut().resource_mut::<Flag>().0 = true;
        app.update();
        assert!(checked(&app, node));
        assert!(shown(&app, node));

        app.world_mut().resource_mut::<Flag>().0 = false;
        app.update();
        assert!(!checked(&app, node));
        assert!(!shown(&app, node));
    }

    #[test]
    fn activating_it_calls_the_handler_with_the_requested_state() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            checkbox(Binding::new(false, |world, value| {
                world.resource_mut::<Requested>().0.push(value);
            })),
        );

        request(&mut app, node, true);
        request(&mut app, node, false);

        assert_eq!(
            app.world().resource::<Requested>().0,
            [true, false]
        );
        assert!(!checked(&app, node), "it does not toggle itself");
    }
}
