//! A click on a control whose press and release land on different
//! nodes in it.
//!
//! Bevy sends a [`PointerClick`] only for a press and a release on
//! the same node, so one that starts on a button's label and ends on
//! its padding, a point away, would do nothing. It is sent to the
//! button itself here.

use bevy::app::App;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::query::{Or, With};
use bevy::ecs::system::{Commands, Query};
use bevy::ecs::world::World;
use bevy::picking::events::{
    PointerCancel, PointerClick, PointerDragEnd, PointerPress,
    PointerRelease,
};
use bevy::platform::time::Instant;
use bevy::ui::Pressed;
use bevy::ui_widgets::{Button, Checkbox, MenuItem};

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(press)
        .add_observer(release)
        .add_observer(forget::<PointerDragEnd>)
        .add_observer(forget::<PointerCancel>);
}

/// What a click is sent to.
type Control = Or<(With<Button>, With<Checkbox>, With<MenuItem>)>;

/// On a control with a pointer button down on it: the press, and the
/// node it landed on.
#[derive(Component)]
struct Press {
    event: PointerPress,
    node: Entity,
    at: Instant,
}

fn press(
    press: On<PointerPress>,
    controls: Query<(), Control>,
    mut commands: Commands,
) {
    if controls.contains(press.event_target()) {
        commands.entity(press.event_target()).try_insert(Press {
            event: press.event().clone(),
            node: press.original_event_target(),
            at: Instant::now(),
        });
    }
}

fn release(
    release: On<PointerRelease>,
    presses: Query<&Press>,
    mut commands: Commands,
) {
    let control = release.event_target();
    let Ok(Press { event, node, at }) = presses.get(control) else {
        return;
    };
    if event.pointer.id != release.pointer.id
        || event.button != release.button
    {
        return;
    }
    commands.entity(control).try_remove::<Press>();
    if *node == release.original_event_target() {
        return;
    }
    let click = PointerClick {
        entity: control,
        pointer: release.pointer.clone(),
        button: release.button,
        hit: release.hit.clone(),
        duration: at.elapsed(),
        count: event.count,
    };
    commands.queue(move |world: &mut World| {
        let Ok(mut entity) = world.get_entity_mut(control) else {
            return;
        };
        // Bevy's controls answer a click only while they are pressed,
        // and the release may have ended that already.
        entity.insert(Pressed);
        world.trigger(click);
        if let Ok(mut entity) = world.get_entity_mut(control) {
            entity.remove::<Pressed>();
        }
    });
}

/// Forgets a press that ends without a release on its control.
fn forget<E: EntityEvent>(
    event: On<E>,
    presses: Query<(), With<Press>>,
    mut commands: Commands,
) {
    if presses.contains(event.event_target()) {
        commands.entity(event.event_target()).try_remove::<Press>();
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::resource::Resource;
    use bevy::math::Vec2;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{
        Location, PointerButton, PointerId,
    };
    use bevy::ui_widgets::ButtonPlugin;

    use super::*;
    use crate::mount;
    use crate::tests::{self, Plain, pointer_press};
    use crate::views::{BehaviorExt, button, label};

    #[derive(Resource, Default)]
    struct Ran(usize);

    /// A button counting what it runs, and its label.
    fn setup() -> (App, Entity, Entity) {
        let mut app = tests::app();
        app.add_plugins(ButtonPlugin).init_resource::<Ran>();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).on_activate(|world| {
                world.resource_mut::<Ran>().0 += 1;
            }),
        );
        let label = app.world().get::<Children>(node).unwrap()[0];
        (app, node, label)
    }

    fn pointer() -> Pointer {
        Pointer::new(
            PointerId::Mouse,
            Location {
                target: NormalizedRenderTarget::None {
                    width: 800,
                    height: 600,
                },
                position: Vec2::ZERO,
            },
        )
    }

    fn press_on(app: &mut App, on: Entity) {
        pointer_press(app, on, PointerButton::Primary, Vec2::ZERO);
        app.update();
    }

    fn release_on(app: &mut App, on: Entity) {
        app.world_mut().trigger(PointerRelease {
            entity: on,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
        });
        app.update();
    }

    fn ran(app: &App) -> usize {
        app.world().resource::<Ran>().0
    }

    #[test]
    fn a_press_on_the_label_let_go_on_the_padding_clicks_once() {
        let (mut app, node, label) = setup();

        press_on(&mut app, label);
        release_on(&mut app, node);

        assert_eq!(ran(&app), 1);
        assert!(app.world().get::<Pressed>(node).is_none());
    }

    #[test]
    fn a_press_let_go_where_it_landed_is_left_to_bevy() {
        let (mut app, _, label) = setup();

        press_on(&mut app, label);
        release_on(&mut app, label);

        assert_eq!(ran(&app), 0);
    }

    #[test]
    fn a_press_dragged_off_the_button_does_not_click() {
        let (mut app, node, label) = setup();

        press_on(&mut app, label);
        app.world_mut().trigger(PointerDragEnd {
            entity: label,
            pointer: pointer(),
            button: PointerButton::Primary,
            distance: Vec2::ONE,
        });
        app.update();
        release_on(&mut app, node);

        assert_eq!(ran(&app), 0);
    }
}
