//! Views animating in and out: the states a view's root is in on its
//! first frame, while it enters and while it leaves, and the
//! collapse and expansion of the space it occupies.
//!
//! A view a `keyed` or `each` with a presence builds after its first
//! build enters in two steps. It is held out of the layout and
//! hidden until its natural size has been measured, then its space
//! expands from nothing, and only then is it released and animates in
//! from its [`Entering`] state. A view it removes leaves in two steps
//! too: it animates out to its [`Leaving`] state, then its space
//! collapses.

use bevy::camera::visibility::Visibility;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::resource::Resource;
use bevy::ecs::world::{EntityWorldMut, World};
use bevy::picking::Pickable;
use bevy::ui::{
    ComputedNode, Display, FlexDirection, Node, Overflow,
    PositionType, UiRect, Val, px,
};

/// On a view's root for its first frame, so a `.when::<Entering, _>`
/// rule sets where it animates in from. A view built after the first
/// build keeps it until its space has expanded.
///
/// Only views with a rule depending on it receive it: the rule
/// requests it when it is built.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Entering;

/// On the root of a view a `keyed` or `each` removed, while it
/// animates out. Only a view whose root element has a transition
/// does: others are despawned at once.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Leaving;

/// The nodes [`Entering`] was inserted on since the last update, to
/// remove it from after the update writes them once.
#[derive(Resource, Default, Debug)]
pub struct Entrances(pub Vec<Entity>);

/// Inserts [`Entering`] on `node` until the end of the next update.
pub(crate) fn enter(world: &mut World, node: Entity) {
    if let Ok(mut entity) = world.get_entity_mut(node) {
        entity.insert(Entering);
        world.resource_mut::<Entrances>().0.push(node);
    }
}

/// Removes [`Entering`] from every node that has been written with
/// it. The removal marks them dirty, so they animate in from the next
/// update.
pub(crate) fn clear_entering(world: &mut World) {
    let entered =
        core::mem::take(&mut world.resource_mut::<Entrances>().0);
    for node in entered {
        if let Ok(mut entity) = world.get_entity_mut(node) {
            entity.remove::<Entering>();
        }
    }
}

/// Inserts [`Leaving`] on `node`, and stops it and every node under
/// it from being picked.
pub(crate) fn leave(world: &mut World, node: Entity) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    entity.insert(Leaving);
    ignore_pointer(world, node);
}

/// Stops `node` and every node under it from being picked, and
/// returns what each had been set to.
pub(crate) fn ignore_pointer(
    world: &mut World,
    node: Entity,
) -> Vec<(Entity, Option<Pickable>)> {
    let mut previous = Vec::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        let Ok(mut entity) = world.get_entity_mut(node) else {
            continue;
        };
        previous.push((node, entity.get::<Pickable>().copied()));
        entity.insert(Pickable::IGNORE);
        if let Some(children) = entity.get::<Children>() {
            stack.extend(children.iter());
        }
    }
    previous
}

/// What a node was before a hold or a collapse changed how it
/// occupies space, restored when it is released.
#[derive(Clone, Copy, Debug)]
struct SavedLayout {
    position_type: PositionType,
    inset: UiRect,
    overflow: Overflow,
    flex_shrink: f32,
    padding: UiRect,
    border: UiRect,
    margin: UiRect,
    width: Val,
    height: Val,
    min_width: Val,
    min_height: Val,
    visibility: Visibility,
}

impl SavedLayout {
    /// The layout fields of `ui` that set the space it occupies, and
    /// `visibility`.
    fn of(ui: &Node, visibility: Visibility) -> Self {
        Self {
            position_type: ui.position_type,
            inset: UiRect {
                left: ui.left,
                right: ui.right,
                top: ui.top,
                bottom: ui.bottom,
            },
            overflow: ui.overflow,
            flex_shrink: ui.flex_shrink,
            padding: ui.padding,
            border: ui.border,
            margin: ui.margin,
            width: ui.width,
            height: ui.height,
            min_width: ui.min_width,
            min_height: ui.min_height,
            visibility,
        }
    }

    /// Writes these layout fields back to `ui`.
    fn apply_to(&self, ui: &mut Node) {
        ui.position_type = self.position_type;
        ui.left = self.inset.left;
        ui.right = self.inset.right;
        ui.top = self.inset.top;
        ui.bottom = self.inset.bottom;
        ui.overflow = self.overflow;
        ui.flex_shrink = self.flex_shrink;
        ui.padding = self.padding;
        ui.border = self.border;
        ui.margin = self.margin;
        ui.width = self.width;
        ui.height = self.height;
        ui.min_width = self.min_width;
        ui.min_height = self.min_height;
    }
}

/// Runs `write` on the layout fields a held node is restored to once
/// released, leaving the node itself unchanged during the hold. False
/// when it is not held.
pub(crate) fn write_held(
    entity: &mut EntityWorldMut,
    write: impl FnOnce(&mut Node),
) -> bool {
    let Some(mut held) = entity.get_mut::<Held>() else {
        return false;
    };
    let mut ui = Node::default();
    held.saved_layout.apply_to(&mut ui);
    write(&mut ui);
    held.saved_layout =
        SavedLayout::of(&ui, held.saved_layout.visibility);
    true
}

/// On the root of a view built after the first build, from the moment
/// it is built until it is released: out of the layout, so it
/// occupies no space while its natural size is measured, hidden and
/// not pickable.
#[derive(Component, Debug)]
pub struct Held {
    saved_layout: SavedLayout,
    /// The `Pickable` each node under it had, to restore.
    saved_pickables: Vec<(Entity, Option<Pickable>)>,
}

/// On a node whose space is collapsing or expanding: its natural size
/// along its parent's main axis, and what occupies space around it.
#[derive(Component, Clone, Copy, Debug)]
pub struct Collapsing {
    size: f32,
    gap: f32,
    /// Whether the parent lays its children out in a row.
    row: bool,
    /// Whether the node is its parent's first child, so the gap to
    /// remove is after it, not before.
    first: bool,
    padding: UiRect,
    border: UiRect,
    margin: UiRect,
}

fn px_of(val: Val) -> f32 {
    match val {
        Val::Px(px) => px,
        _ => 0.0,
    }
}

/// `val` scaled by `factor`, if it is a length.
fn scaled(val: Val, factor: f32) -> Val {
    match val {
        Val::Px(length) => px(length * factor),
        _ => px(0.0),
    }
}

/// How `node` is laid out in its parent, measured from its current
/// layout.
fn measure(world: &World, node: Entity) -> Collapsing {
    let entity = world.entity(node);
    let size = entity
        .get::<ComputedNode>()
        .map(|computed| {
            computed.size() * computed.inverse_scale_factor()
        })
        .unwrap_or_default();
    let parent = entity.get::<ChildOf>().map(ChildOf::parent);
    let layout = parent.and_then(|parent| world.get::<Node>(parent));
    let row = layout.is_some_and(|layout| {
        matches!(
            layout.flex_direction,
            FlexDirection::Row | FlexDirection::RowReverse
        )
    });
    let gap = layout.map_or(0.0, |layout| {
        px_of(if row {
            layout.column_gap
        } else {
            layout.row_gap
        })
    });
    let siblings =
        parent.and_then(|parent| world.get::<Children>(parent));
    let first = siblings
        .is_some_and(|children| children.first() == Some(&node));
    // Nodes that occupy no space leave no gap beside the node either.
    let alone = siblings.is_none_or(|children| {
        !children.iter().copied().any(|sibling| {
            sibling != node
                && world.get::<Node>(sibling).is_some_and(|ui| {
                    ui.position_type == PositionType::Relative
                        && ui.display != Display::None
                })
        })
    });
    let ui = world.get::<Node>(node);
    Collapsing {
        size: if row { size.x } else { size.y },
        gap: if alone { 0.0 } else { gap },
        row,
        first,
        padding: ui.map_or(UiRect::ZERO, |ui| ui.padding),
        border: ui.map_or(UiRect::ZERO, |ui| ui.border),
        margin: ui.map_or(UiRect::ZERO, |ui| ui.margin),
    }
}

/// Keeps `node`, just built, out of the layout and hidden,
/// until the layout that runs next has sized it for [`collapse`] to
/// measure.
pub(crate) fn hold(world: &mut World, node: Entity) {
    let Some(ui) = world.get::<Node>(node) else {
        return;
    };
    let before = SavedLayout::of(
        ui,
        world.get::<Visibility>(node).copied().unwrap_or_default(),
    );
    let row = world
        .get::<ChildOf>(node)
        .and_then(|child| world.get::<Node>(child.parent()))
        .is_some_and(|parent| {
            matches!(
                parent.flex_direction,
                FlexDirection::Row | FlexDirection::RowReverse
            )
        });
    let unpicked = ignore_pointer(world, node);
    // Spanning the parent across its main axis measures the node at
    // the size it will have in the flow.
    let mut ui = world.get_mut::<Node>(node).expect("a node");
    ui.position_type = PositionType::Absolute;
    if row {
        ui.top = px(0.0);
        ui.bottom = px(0.0);
    } else {
        ui.left = px(0.0);
        ui.right = px(0.0);
    }
    world.entity_mut(node).insert((
        Held {
            saved_layout: before,
            saved_pickables: unpicked,
        },
        Visibility::Hidden,
    ));
    world
        .resource_mut::<Entrances>()
        .0
        .retain(|&entered| entered != node);
}

/// Sets the space `node` occupies along its parent's main axis,
/// `progress` of the way from its natural size to nothing, the
/// parent's gap beside it included. The first call measures it and
/// clips it, and restores a held node to the layout.
pub(crate) fn collapse(
    world: &mut World,
    node: Entity,
    progress: f32,
) {
    if world.get_entity(node).is_err() {
        return;
    }
    let collapsing = match world.get::<Collapsing>(node) {
        Some(collapsing) => *collapsing,
        None => {
            let collapsing = measure(world, node);
            world.entity_mut(node).insert(collapsing);
            collapsing
        }
    };
    let held = world.get::<Held>(node).map(|held| held.saved_layout);
    // A floating node (a tooltip, a menu, a popover: absolutely
    // positioned, or by a `Popover`) is out of its parent's flow, so
    // collapsing it frees no space and only squeezes its content as
    // it leaves. A held one is restored to its saved layout and
    // visibility.
    let position =
        held.map(|before| before.position_type).or_else(|| {
            world.get::<Node>(node).map(|ui| ui.position_type)
        });
    if position == Some(PositionType::Absolute)
        || world
            .get::<bevy::ui_widgets::popover::Popover>(node)
            .is_some()
    {
        if let Some(before) = held {
            if let Some(mut ui) = world.get_mut::<Node>(node) {
                before.apply_to(&mut ui);
            }
            if let Some(mut visibility) =
                world.get_mut::<Visibility>(node)
            {
                *visibility = before.visibility;
            }
        }
        return;
    }
    let remaining = 1.0 - progress;
    // A negative margin removes the parent's gap. bevy_ui lays it
    // out wrongly beside a node under a pixel in size, so the node
    // keeps that much and the margin removes it too.
    let natural = collapsing.size * remaining;
    let own = if collapsing.gap > 0.0 {
        natural.max(1.0)
    } else {
        natural
    };
    let size = px(own);
    let gap = natural - own - collapsing.gap * progress;
    let Some(mut ui) = world.get_mut::<Node>(node) else {
        return;
    };
    if let Some(before) = held {
        ui.position_type = before.position_type;
        ui.left = before.inset.left;
        ui.right = before.inset.right;
        ui.top = before.inset.top;
        ui.bottom = before.inset.bottom;
    }
    ui.overflow = Overflow::clip();
    // With a shrink under 1 a negative margin makes bevy_ui lay the
    // parent out at nothing, so the node shrinks, and its minimum
    // size, set below, prevents that.
    ui.flex_shrink = 1.0;
    let (padding, border, margin) =
        (collapsing.padding, collapsing.border, collapsing.margin);
    if collapsing.row {
        ui.width = size;
        ui.min_width = size;
        ui.padding.left = scaled(padding.left, remaining);
        ui.padding.right = scaled(padding.right, remaining);
        ui.border.left = scaled(border.left, remaining);
        ui.border.right = scaled(border.right, remaining);
        ui.margin.left = scaled(margin.left, remaining);
        ui.margin.right = scaled(margin.right, remaining);
        if collapsing.first {
            ui.margin.right = px(px_of(ui.margin.right) + gap);
        } else {
            ui.margin.left = px(px_of(ui.margin.left) + gap);
        }
    } else {
        ui.height = size;
        ui.min_height = size;
        ui.padding.top = scaled(padding.top, remaining);
        ui.padding.bottom = scaled(padding.bottom, remaining);
        ui.border.top = scaled(border.top, remaining);
        ui.border.bottom = scaled(border.bottom, remaining);
        ui.margin.top = scaled(margin.top, remaining);
        ui.margin.bottom = scaled(margin.bottom, remaining);
        if collapsing.first {
            ui.margin.bottom = px(px_of(ui.margin.bottom) + gap);
        } else {
            ui.margin.top = px(px_of(ui.margin.top) + gap);
        }
    }
    if let Some(before) = held
        && let Some(mut visibility) =
            world.get_mut::<Visibility>(node)
    {
        *visibility = before.visibility;
    }
}

/// Restores `node`: laid out as it was built, visible, pickable,
/// and without [`Entering`], so its animation in from that state
/// starts.
pub(crate) fn release(world: &mut World, node: Entity) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    entity.remove::<Collapsing>();
    entity.remove::<Entering>();
    let Some(held) = entity.take::<Held>() else {
        return;
    };
    let before = held.saved_layout;
    if let Some(mut ui) = entity.get_mut::<Node>() {
        before.apply_to(&mut ui);
    }
    entity.insert(before.visibility);
    for (node, pickable) in held.saved_pickables {
        let Ok(mut entity) = world.get_entity_mut(node) else {
            continue;
        };
        match pickable {
            Some(pickable) => entity.insert(pickable),
            None => entity.remove::<Pickable>(),
        };
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use bevy::app::App;
    use bevy::color::{Alpha, Color};
    use bevy::ecs::relationship::RelationshipTarget;
    use bevy::text::TextColor;
    use bevy::time::{TimePlugin, TimeUpdateStrategy};
    use fynix::{Curve, ScopedExt};

    use super::*;
    use crate::tokens::{
        MotionTokens, SpacingTokens, TextTokens, Tone,
    };
    use crate::views::{Label, column, label};
    use crate::{
        Bevy, FynixPlugin, Theme, ViewExt, each, mount, resource,
    };

    struct Test;

    impl TextTokens for Test {
        fn tone(&self, _: Tone) -> Color {
            Color::WHITE
        }

        fn body_size(&self) -> f32 {
            14.0
        }

        fn small_size(&self) -> f32 {
            11.0
        }
    }

    impl SpacingTokens for Test {
        fn gap(&self) -> f32 {
            4.0
        }

        fn row_height(&self) -> f32 {
            20.0
        }

        fn radius(&self) -> f32 {
            0.0
        }
    }

    impl MotionTokens for Test {
        fn interact(&self) -> Curve {
            Curve {
                duration: Duration::from_millis(100),
                ease: |t| t,
            }
        }

        fn expand(&self) -> Curve {
            self.interact()
        }
    }

    #[derive(Resource)]
    struct Ids(Vec<u32>);

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((TimePlugin, FynixPlugin::<Test>::default()))
            .insert_resource(Theme(Test))
            .insert_resource(Ids(vec![1, 2]))
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                Duration::from_millis(50),
            ));
        // The first update only starts the clock.
        app.update();
        app
    }

    fn alpha(app: &App, node: Entity) -> f32 {
        app.world()
            .get::<TextColor>(node)
            .expect("a label")
            .0
            .alpha()
    }

    fn faded(label: Label, _: &Test) -> Label {
        label.opacity(0.0)
    }

    /// A row that fades in and out.
    fn row(id: &u32) -> fynix::AnyView<Bevy, Test> {
        label(id.to_string())
            .when::<Entering, _>(faded)
            .when::<Leaving, _>(faded)
            .transition(Test::interact)
            .boxed()
    }

    fn list(app: &mut App) -> Entity {
        mount::<Test>(
            app.world_mut(),
            column((each(
                resource::<Ids, _>(|ids| ids.0.clone()),
                |id| *id,
                row,
            )
            .presence(Test::interact),)),
        )
    }

    fn rows(app: &App, root: Entity) -> Vec<Entity> {
        let container = app.world().get::<Children>(root).unwrap()[0];
        app.world()
            .get::<Children>(container)
            .map(|children| children.iter().collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_view_starts_in_its_entering_state_and_animates_out_of_it() {
        let mut app = app();
        let node = mount::<Test>(
            app.world_mut(),
            label("x")
                .when::<Entering, _>(faded)
                .transition(Test::interact),
        );
        assert_eq!(alpha(&app, node), 0.0, "written entering");

        app.update();
        assert!(app.world().get::<Entering>(node).is_none());
        assert_eq!(alpha(&app, node), 0.0, "lets go after one write");

        app.update();
        assert_eq!(alpha(&app, node), 0.5, "50ms of 100ms");
        app.update();
        assert_eq!(alpha(&app, node), 1.0);
    }

    #[test]
    fn a_dropped_row_fades_collapses_and_is_despawned() {
        let mut app = app();
        let root = list(&mut app);
        // Past the rows' own entrance.
        for _ in 0..3 {
            app.update();
        }
        let two = rows(&app, root)[1];
        assert_eq!(alpha(&app, two), 1.0);

        app.world_mut().resource_mut::<Ids>().0 = vec![1];
        app.update();
        assert!(app.world().get::<Leaving>(two).is_some());
        assert_eq!(
            app.world().get::<Pickable>(two),
            Some(&Pickable::IGNORE)
        );

        app.update();
        assert_eq!(alpha(&app, two), 0.5, "fading");
        app.update();
        assert_eq!(alpha(&app, two), 0.0);
        assert!(
            app.world().get::<Collapsing>(two).is_some(),
            "then collapsing"
        );

        app.update();
        app.update();
        assert!(app.world().get_entity(two).is_err());
        assert_eq!(rows(&app, root).len(), 1);
    }

    #[test]
    fn a_floating_node_keeps_its_size_while_collapsing() {
        let mut app = app();
        let root = list(&mut app);
        let two = rows(&app, root)[1];
        let before = app.world().get::<Node>(two).unwrap().clone();
        app.world_mut().get_mut::<Node>(two).unwrap().position_type =
            PositionType::Absolute;

        collapse(app.world_mut(), two, 0.5);

        let ui = app.world().get::<Node>(two).unwrap();
        assert_eq!(
            (ui.width, ui.height, ui.margin, ui.overflow),
            (
                before.width,
                before.height,
                before.margin,
                before.overflow
            ),
            "out of flow, so not collapsed"
        );
    }

    #[test]
    fn a_held_node_made_floating_restores_its_saved_layout() {
        let mut app = app();
        let root = list(&mut app);
        let two = rows(&app, root)[1];
        let saved = {
            let mut ui =
                app.world_mut().get_mut::<Node>(two).unwrap();
            ui.height = Val::Px(20.0);
            ui.clone()
        };
        hold(app.world_mut(), two);
        collapse(app.world_mut(), two, 1.0);
        write_held(&mut app.world_mut().entity_mut(two), |ui| {
            ui.position_type = PositionType::Absolute;
        });

        collapse(app.world_mut(), two, 0.5);

        let ui = app.world().get::<Node>(two).unwrap();
        assert_eq!(
            (ui.position_type, ui.height, ui.overflow),
            (PositionType::Absolute, saved.height, saved.overflow)
        );
    }

    #[test]
    fn a_collapse_removes_the_gap_before_the_node() {
        let mut app = app();
        let root = list(&mut app);
        let two = rows(&app, root)[1];
        let container = app.world().get::<Children>(root).unwrap()[0];
        let mut layout =
            app.world_mut().get_mut::<Node>(container).unwrap();
        layout.flex_direction = FlexDirection::Column;
        layout.row_gap = px(10.0);

        collapse(app.world_mut(), two, 0.5);

        let ui = app.world().get::<Node>(two).unwrap();
        assert_eq!(
            ui.height,
            px(1.0),
            "nothing measured without layout, so the one pixel kept"
        );
        assert_eq!(
            ui.margin.top,
            px(-6.0),
            "5 of the gap and the pixel"
        );
    }
}
