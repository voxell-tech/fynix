//! A row of mutually exclusive options.

use bevy::color::{Alpha, Color};
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::Children;
use bevy::ecs::world::World;
use bevy::ui::{Overflow, UiRect, percent, px};

use crate::prop::{Binding, Prop, Write};
use crate::style::style;
use crate::tokens::{
    MotionTokens, SpacingTokens, SurfaceTokens, TextTokens, Tone,
};
use crate::views::frame::{Frame, FrameProps};
use crate::views::{BehaviorExt, button, label};
use crate::{Bevy, Cx, ScopedExt, StateExt, Styled, View};

/// A [`Frame`] holding one button per option, the one at the index
/// `active` names filled with the theme's accent.
pub struct Segmented {
    pub frame: Frame,
    pub options: Vec<String>,
    active: Prop<usize>,
    on_select: Write<usize>,
}

/// A [`Segmented`] row of `options`. Activating a segment writes its
/// index to `active`. The row does not change `active` itself, so a
/// bound one follows what is written to the world, and the segments
/// are restyled in place.
pub fn segmented<S: Into<String>>(
    options: impl IntoIterator<Item = S>,
    active: Binding<usize>,
) -> Segmented {
    Segmented {
        frame: Frame::unset(),
        options: options.into_iter().map(Into::into).collect(),
        active: active.value,
        on_select: active.write,
    }
}

impl FrameProps for Segmented {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// On a [`Segmented`]'s root node: what runs when a segment is
/// picked.
#[derive(Component)]
struct Segments {
    on_select: Write<usize>,
}

/// On the segment its row's active index names.
#[derive(Component)]
struct Active;

/// The room between the track and the segments inside it.
const TRACK_INSET: f32 = 3.0;

/// A segment at rest: clear on the track, its text dim, lighting up
/// under the pointer; rounded all round, inset from the track's edge.
fn resting<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    style::<T>()
        .frame(|frame, theme| {
            frame
                .height(px(
                    (theme.row() - 2.0 * TRACK_INSET).max(20.0)
                ))
                .radius((theme.radius() - TRACK_INSET).max(2.0))
                .grow(1.0)
                .border(1.0)
                .border_color(Color::NONE)
        })
        .fill(|_| Color::NONE)
        .tone(Tone::Dim)
        .hovered(|look| {
            look.fill(|theme| theme.hover()).tone(Tone::Body)
        })
        .pressed(|look| {
            look.fill(|theme| theme.pressed()).tone(Tone::Body)
        })
        .transition(T::interact)
        .apply(cx);
}

/// The active segment: a soft wash of the accent with a fine accent
/// edge and accent text, the way an "on" control looks elsewhere,
/// rather than a solid block.
fn lit<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + 'static,
{
    let wash = |theme: &T| theme.accent().with_alpha(0.16);
    style::<T>()
        .frame(|frame, theme: &T| {
            frame.border_color(theme.accent().with_alpha(0.4))
        })
        .fill(wash)
        .tone(Tone::Accent)
        .label(|label, _| label.bold(true))
        .hovered(|look| look.fill(wash).tone(Tone::Accent))
        .pressed(|look| look.fill(wash).tone(Tone::Accent))
        .apply(cx);
}

fn select(world: &mut World, root: Entity, index: usize) {
    let Some(segments) = world
        .get_entity_mut(root)
        .ok()
        .and_then(|mut entity| entity.take::<Segments>())
    else {
        return;
    };
    (segments.on_select)(world, index);
    if let Ok(mut entity) = world.get_entity_mut(root) {
        entity.insert(segments);
    }
}

impl<T> View<Bevy, T> for Segmented
where
    T: TextTokens
        + SurfaceTokens
        + SpacingTokens
        + MotionTokens
        + Send
        + Sync
        + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        cx.scope(|cx| {
            cx.defaults(|cx| {
                cx.root(|cx| {
                    // A sunken track the segments sit in.
                    cx.set::<Frame>(|frame, theme: &T| {
                        frame
                            .width(percent(100.0))
                            .gap(2.0)
                            .padding(UiRect::all(px(TRACK_INSET)))
                            .radius(theme.radius())
                            .fill(theme.fill())
                            .border(1.0)
                            .border_color(theme.hairline())
                            .overflow(Overflow::clip())
                    });
                });
            });
            let chosen = self.active.get(cx.world);
            let root = cx.build(self.frame);
            cx.world.entity_mut(root).insert(Segments {
                on_select: self.on_select,
            });
            cx.under(root, |cx| {
                for (index, text) in
                    self.options.into_iter().enumerate()
                {
                    let segment = button(label(text))
                        .rules(resting)
                        .when::<Active, _>(lit)
                        .on_activate(move |world| {
                            select(world, root, index);
                        });
                    // Active from the start, so it is drawn so at
                    // the first write.
                    if chosen == Some(index) {
                        cx.build(segment.seeded(Active));
                    } else {
                        cx.build(segment);
                    }
                }
            });
            cx.effect(root, self.active, choose);
            root
        })
    }
}

/// Gives [`Active`] to the segment of the [`Segmented`] at `root`
/// that `now` names, and to no other.
fn choose(world: &mut World, root: Entity, &now: &usize) {
    let Some(segments) = world
        .get::<Children>(root)
        .map(|children| children.iter().copied().collect::<Vec<_>>())
    else {
        return;
    };
    for (index, segment) in segments.into_iter().enumerate() {
        let Ok(mut entity) = world.get_entity_mut(segment) else {
            continue;
        };
        match (index == now, entity.contains::<Active>()) {
            (true, false) => {
                entity.insert(Active);
            }
            (false, true) => {
                entity.remove::<Active>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use bevy::app::App;
    use bevy::color::Color;
    use bevy::ecs::relationship::RelationshipTarget;
    use bevy::ecs::resource::Resource;
    use bevy::text::{FontWeight, TextColor, TextFont};
    use bevy::ui::BackgroundColor;
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::tests::{self, Plain};
    use crate::{mount, resource};

    const ACCENT: Color = Color::srgb(0.9, 0.5, 0.1);
    const ON_ACCENT: Color = Color::srgb(0.1, 0.1, 0.1);

    /// The segment the app says is active.
    #[derive(Resource)]
    struct Which(usize);

    /// The indices the row reported, in order.
    #[derive(Resource, Default)]
    struct Picked(Vec<usize>);

    fn app() -> App {
        let mut app = tests::app_with(Plain {
            duration: Duration::ZERO,
            accent: Some(ACCENT),
            on_accent: Some(ON_ACCENT),
            ..Plain::default()
        });
        app.insert_resource(Which(1)).init_resource::<Picked>();
        app
    }

    fn row_of_three() -> Segmented {
        segmented(
            ["a", "b", "c"],
            Binding::new(
                resource::<Which, _>(|which| which.0),
                |world, index| {
                    world.resource_mut::<Picked>().0.push(index);
                },
            ),
        )
    }

    fn segments(app: &App, root: Entity) -> Vec<Entity> {
        app.world()
            .get::<Children>(root)
            .map(|children| children.iter().collect())
            .unwrap_or_default()
    }

    fn fills(app: &App, root: Entity) -> Vec<Color> {
        segments(app, root)
            .into_iter()
            .map(|node| {
                app.world().get::<BackgroundColor>(node).unwrap().0
            })
            .collect()
    }

    fn weight(app: &App, segment: Entity) -> FontWeight {
        let label = segments(app, segment)[0];
        app.world().get::<TextFont>(label).unwrap().weight
    }

    /// The theme [`app`] runs with, for the inks it gives tones.
    fn theme() -> Plain {
        Plain {
            duration: Duration::ZERO,
            accent: Some(ACCENT),
            on_accent: Some(ON_ACCENT),
            ..Plain::default()
        }
    }

    #[test]
    fn the_active_label_is_drawn_in_accent_and_follows_the_choice() {
        let (dim, accent) =
            (theme().tone(Tone::Dim), theme().tone(Tone::Accent));
        let mut app = app();
        let root = mount::<Plain>(app.world_mut(), row_of_three());
        let nodes = segments(&app, root);
        let inks = |app: &App| {
            nodes
                .iter()
                .map(|&node| {
                    let label = segments(app, node)[0];
                    app.world().get::<TextColor>(label).unwrap().0
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(inks(&app), [dim, accent, dim]);

        app.world_mut().resource_mut::<Which>().0 = 0;
        app.update();

        assert_eq!(inks(&app), [accent, dim, dim]);
    }

    #[test]
    fn activating_a_segment_calls_the_handler_with_its_index() {
        let mut app = app();
        let root = mount::<Plain>(app.world_mut(), row_of_three());
        let nodes = segments(&app, root);

        for index in [2, 0, 1] {
            app.world_mut().trigger(Activate {
                entity: nodes[index],
            });
        }
        app.update();

        assert_eq!(app.world().resource::<Picked>().0, [2, 0, 1]);
    }

    #[test]
    fn the_active_look_moves_with_the_bound_value_without_a_rebuild()
    {
        let mut app = app();
        let root = mount::<Plain>(app.world_mut(), row_of_three());
        let before = segments(&app, root);

        app.world_mut().resource_mut::<Which>().0 = 2;
        app.update();

        assert_eq!(segments(&app, root), before, "same nodes");
        // Clear at rest on the track; the active one a wash of the
        // accent.
        let fills = fills(&app, root);
        assert_eq!(fills[0].alpha(), 0.0);
        assert_eq!(fills[1].alpha(), 0.0);
        assert_eq!(fills[2], ACCENT.with_alpha(0.16));
        assert_eq!(weight(&app, before[1]), FontWeight::NORMAL);
        assert_eq!(weight(&app, before[2]), FontWeight::BOLD);
    }
}
