//! A surface floating over everything else, anchored to what opened
//! it.

use bevy::app::App;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::resource::Resource;
use bevy::ecs::system::Commands;
use bevy::ecs::world::World;
use bevy::input::keyboard::KeyCode;
use bevy::math::Rect;
use bevy::picking::Pickable;
use bevy::picking::events::PointerPress;
use bevy::ui::{OverrideClip, PositionType, UiRect, Val, px};
use bevy::ui_widgets::popover::{
    Popover, PopoverAlign, PopoverPlacement, PopoverSide,
};

use crate::accessibility::{Action, Role, describe, on_action};
use crate::shortcut::{
    Chord, CommandId, CommandSpec, Layer, Scope, ScopeId, ScopeSpec,
    ShortcutAppExt,
};
use crate::tokens::{SpacingTokens, SurfaceTokens};
use crate::views::frame::{Frame, FrameProps};
use crate::views::menu::{MENU_Z, menu_surface};
use crate::views::stack::{column, overlay, row};
use crate::{Bevy, Cx, ScopedExt, Styled, View, ViewSeq};

/// What runs when a [`Popup`] is dismissed, passed its root.
type Dismiss = fn(&mut World, Entity);

/// The scope of an open [`Popup`].
pub const POPUP: ScopeId = ScopeId("popup");

/// The command that dismisses the popup opened last.
pub const DISMISS: CommandId = CommandId("popup.dismiss");

/// On a popup's root, the backdrop that fills the window behind it
/// and dismisses it when pressed: what an app's own input (a canvas
/// under the UI) should treat as UI while the popup is open.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PopupBackdrop;

/// On a popup's root: what dismisses it, and its place among the
/// popups opened.
#[derive(Component, Clone, Copy)]
struct DismissHandler {
    run: Dismiss,
    open_order: u64,
}

/// The place of the popup whose root is `node` among the popups
/// opened, if it is one.
pub(crate) fn open_order(world: &World, node: Entity) -> Option<u64> {
    world
        .get::<DismissHandler>(node)
        .map(|dismiss| dismiss.open_order)
}

/// How many popups have been opened.
#[derive(Resource, Default)]
struct OpenCount(u64);

/// Registers the popup's scope and binds Escape to its dismissal.
pub(crate) fn plugin(app: &mut App) {
    app.add_scope(ScopeSpec {
        id: POPUP,
        label: "Popup",
        layer: Layer::Modal,
        active: None,
    })
    .add_command(
        CommandSpec {
            id: DISMISS,
            label: "Close the popup",
            scope: POPUP,
            run: |world, _| {
                let newest = world
                    .try_query::<(Entity, &DismissHandler)>()
                    .and_then(|mut open| {
                        open.iter(world)
                            .max_by_key(|(_, dismiss)| {
                                dismiss.open_order
                            })
                            .map(|(root, dismiss)| {
                                (root, dismiss.run)
                            })
                    });
                if let Some((root, dismiss)) = newest {
                    dismiss(world, root);
                }
            },
            enabled: |_| true,
            repeat: false,
        },
        &[Chord::key(KeyCode::Escape)],
    );
}

/// `content` in a column on a menu surface, positioned against an
/// anchor in its parent and placed by [`Popover`] where the window
/// clips least of it, over a backdrop filling the parent. A press on
/// the backdrop runs the dismiss handler, which despawns the popup
/// unless set, and so does [`DISMISS`], which Escape is bound to. Its
/// frame styles the surface.
pub struct Popup<C> {
    pub frame: Frame,
    content: C,
    anchor: Rect,
    placements: Vec<PopoverPlacement>,
    on_dismiss: Dismiss,
}

/// A [`Popup`] of `content` against `anchor`, in its parent's logical
/// pixels: the rect of what opened it, or a point as a zero-size
/// rect.
pub fn popup<C>(anchor: Rect, content: C) -> Popup<C> {
    Popup {
        frame: Frame::unset(),
        content,
        anchor,
        placements: corners(0.0),
        on_dismiss: |world, root| {
            if let Ok(entity) = world.get_entity_mut(root) {
                entity.despawn();
            }
        },
    }
}

impl<C> Popup<C> {
    /// Where the surface may be placed against its anchor, the one
    /// the window clips least being chosen. [`corners`] when unset.
    pub fn placements(
        mut self,
        placements: Vec<PopoverPlacement>,
    ) -> Self {
        self.placements = placements;
        self
    }

    /// What a press on the backdrop or [`DISMISS`] runs instead of
    /// despawning the popup.
    pub fn on_dismiss(mut self, on_dismiss: Dismiss) -> Self {
        self.on_dismiss = on_dismiss;
        self
    }
}

impl<C> FrameProps for Popup<C> {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// Below the anchor, then above it, each lined up with its left edge,
/// then its right, `gap` away from it.
pub fn corners(gap: f32) -> Vec<PopoverPlacement> {
    use PopoverAlign::{End, Start};
    use PopoverSide::{Bottom, Top};

    [(Bottom, Start), (Bottom, End), (Top, Start), (Top, End)]
        .into_iter()
        .map(|(side, align)| PopoverPlacement { side, align, gap })
        .collect()
}

impl<T, C> View<Bevy, T> for Popup<C>
where
    T: SurfaceTokens + SpacingTokens + Send + Sync + 'static,
    C: ViewSeq<Bevy, T> + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let Self {
            frame,
            content,
            anchor,
            placements,
            on_dismiss,
        } = self;
        let window_margin = cx.theme().menu_margin();
        let opened = {
            let mut opened = cx
                .world
                .get_resource_or_insert_with(OpenCount::default);
            opened.0 += 1;
            opened.0
        };
        let root = cx.build(
            overlay(())
                .with((
                    Pickable::default(),
                    PopupBackdrop,
                    Scope(POPUP),
                    DismissHandler {
                        run: on_dismiss,
                        open_order: opened,
                    },
                ))
                .z(Some(MENU_Z - 1)),
        );
        cx.world.entity_mut(root).observe(
            move |press: On<PointerPress>, mut commands: Commands| {
                if press.original_event_target()
                    != press.event_target()
                {
                    return;
                }
                let root = press.event_target();
                commands.queue(move |world: &mut World| {
                    on_dismiss(world, root);
                });
            },
        );
        describe(cx.world, root, |described| {
            described.set_role(Role::Dialog);
            described.set_modal();
        });
        on_action(
            cx.world,
            root,
            Action::Collapse,
            Box::new(move |world, root, _| {
                on_dismiss(world, root);
                Ok(())
            }),
        );
        cx.under(root, |cx| {
            let anchor = cx.build(
                row(())
                    .position(PositionType::Absolute)
                    .inset(UiRect::new(
                        px(anchor.min.x),
                        Val::Auto,
                        px(anchor.min.y),
                        Val::Auto,
                    ))
                    .width(px(anchor.width()))
                    .height(px(anchor.height()))
                    // A press on the anchor is one on the backdrop.
                    .with(Pickable::IGNORE),
            );
            cx.under(anchor, |cx| {
                let mut surface = column(content);
                surface.frame = frame;
                cx.build(
                    surface
                        .with((
                            Popover {
                                positions: placements,
                                window_margin,
                            },
                            OverrideClip,
                        ))
                        .rules(|cx: &mut Cx<'_, Bevy, T>| {
                            cx.defaults(menu_surface);
                        }),
                )
            });
        });
        root
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::relationship::RelationshipTarget;
    use bevy::ecs::resource::Resource;
    use bevy::math::Vec2;
    use bevy::picking::pointer::PointerButton;
    use bevy::ui::Node;

    use super::*;
    use crate::mount;
    use crate::tests::{self, Plain};
    use crate::views::label;

    #[derive(Resource, Default)]
    struct Dismissed(u32);

    fn children(app: &App, node: Entity) -> Vec<Entity> {
        app.world().get::<Children>(node).unwrap().iter().collect()
    }

    fn press(app: &mut App, node: Entity) {
        tests::pointer_press(
            app,
            node,
            PointerButton::Primary,
            Vec2::ZERO,
        );
        app.update();
    }

    fn mounted(app: &mut App) -> (Entity, Entity) {
        app.init_resource::<Dismissed>();
        let root = mount::<Plain>(
            app.world_mut(),
            popup(Rect::new(10.0, 20.0, 40.0, 44.0), (label("Cut"),))
                .on_dismiss(|world, _| {
                    world.resource_mut::<Dismissed>().0 += 1;
                }),
        );
        let anchor = children(app, root)[0];
        (root, children(app, anchor)[0])
    }

    #[test]
    fn the_anchor_is_positioned_at_the_given_rect() {
        let mut app = tests::app();
        let (root, _) = mounted(&mut app);

        let anchor = children(&app, root)[0];
        let ui = app.world().get::<Node>(anchor).unwrap();
        assert_eq!((ui.left, ui.top), (px(10.0), px(20.0)));
        assert_eq!((ui.width, ui.height), (px(30.0), px(24.0)));
    }

    #[test]
    fn a_press_on_the_backdrop_dismisses_it_and_one_inside_does_not()
    {
        let mut app = tests::app();
        let (root, surface) = mounted(&mut app);

        press(&mut app, surface);
        assert_eq!(app.world().resource::<Dismissed>().0, 0);

        press(&mut app, root);
        assert_eq!(app.world().resource::<Dismissed>().0, 1);
    }

    #[test]
    fn escape_dismisses_the_one_opened_last() {
        use bevy::input::keyboard::Key;

        #[derive(Resource, Default)]
        struct Closed(Vec<Entity>);

        fn open(app: &mut App) -> Entity {
            mount::<Plain>(
                app.world_mut(),
                popup(Rect::default(), (label("Cut"),)).on_dismiss(
                    |world, root| {
                        world.resource_mut::<Closed>().0.push(root);
                    },
                ),
            )
        }

        let mut app = tests::app();
        tests::keyboard(&mut app);
        app.init_resource::<Closed>();
        open(&mut app);
        let last = open(&mut app);
        app.update();

        tests::key_down(&mut app, KeyCode::Escape, Key::Escape);
        app.update();

        assert_eq!(app.world().resource::<Closed>().0, [last]);
    }
}
