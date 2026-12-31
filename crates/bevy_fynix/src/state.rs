//! Interaction states as components on a node, and the state rules
//! that depend on them.

use core::any::TypeId;
use core::marker::PhantomData;

use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::lifecycle::{Insert, Remove};
use bevy::ecs::observer::On;
use bevy::ecs::query::{Or, With};
use bevy::ecs::resource::Resource;
use bevy::ecs::system::{Commands, Query, ResMut};
use bevy::ecs::world::World;
use bevy::input_focus::{FocusGained, FocusLost};
use bevy::picking::events::{PointerPress, PointerRelease};
use bevy::picking::hover::Hovered as PickingHovered;
use bevy::platform::collections::HashSet;
use fynix::{Condition, ScopedExt, When};

use crate::leave::Entering;
use crate::{Bevy, Cx, Styled, View};

/// The pointer is over the node or one of its descendants.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Hovered;

/// A pointer button is down on the node.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Pressed;

/// The node is being dragged. Nothing sets it here: the app that
/// handles the drag inserts it at the start and removes it at the
/// end, for state rules to depend on.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Dragging;

/// The node or one of its descendants has input focus.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Focused;

fn focus_gained(
    gained: On<FocusGained>,
    watched: Query<(), With<Watched<Focused>>>,
    mut commands: Commands,
) {
    let node = gained.event_target();
    if watched.contains(node) {
        commands.entity(node).insert(Focused);
    }
}

fn focus_lost(
    lost: On<FocusLost>,
    watched: Query<(), With<Watched<Focused>>>,
    mut commands: Commands,
) {
    let node = lost.event_target();
    if watched.contains(node) {
        commands.entity(node).remove::<Focused>();
    }
}

/// The nodes with a rule that depends on the pointer.
type Pointed = Or<(With<Watched<Hovered>>, With<Watched<Pressed>>)>;

/// The copy of Bevy's own hover component onto [`Hovered`]. Bevy
/// counts a hovered descendant as hovering its ancestors, so moving
/// between a node and its children never removes [`Hovered`] from it.
fn sync_hover(
    insert: On<Insert<PickingHovered>>,
    picked: Query<&PickingHovered, Pointed>,
    mut commands: Commands,
) {
    let node = insert.event_target();
    let Ok(picked) = picked.get(node) else {
        return;
    };
    if picked.get() {
        commands.entity(node).insert(Hovered);
    } else {
        commands.entity(node).remove::<(Hovered, Pressed)>();
    }
}

fn press(
    press: On<PointerPress>,
    pointed: Query<(), Pointed>,
    mut commands: Commands,
) {
    let node = press.event_target();
    if pointed.contains(node) {
        commands.entity(node).insert(Pressed);
    }
}

fn release(
    release: On<PointerRelease>,
    pointed: Query<(), Pointed>,
    mut commands: Commands,
) {
    let node = release.event_target();
    if pointed.contains(node) {
        commands.entity(node).remove::<Pressed>();
    }
}

/// The nodes whose state components were inserted or removed since
/// the last update.
#[derive(Resource, Default, Debug)]
pub struct DirtyNodes(pub Vec<Entity>);

fn state_inserted<S: Component>(
    insert: On<Insert<S>>,
    watched: Query<(), With<Watched<S>>>,
    mut dirty: ResMut<DirtyNodes>,
) {
    let node = insert.event_target();
    if watched.contains(node) {
        dirty.0.push(node);
    }
}

fn state_removed<S: Component>(
    remove: On<Remove<S>>,
    watched: Query<(), With<Watched<S>>>,
    mut dirty: ResMut<DirtyNodes>,
) {
    let node = remove.event_target();
    if watched.contains(node) {
        dirty.0.push(node);
    }
}

/// On a node whose state `S` is reported to [`DirtyNodes`].
#[derive(Component)]
struct Watched<S: Component>(PhantomData<fn() -> S>);

/// The states observed so far. Each has one set of observers for all
/// the nodes that watch it: an observer is an entity with a system,
/// which takes longer to create than the node it would be for.
#[derive(Resource, Default)]
struct Observed(HashSet<TypeId>);

/// What [`Observed`] has for the observers of the pointer, which
/// [`Hovered`] and [`Pressed`] share.
struct PointerStates;

/// Records `S` as observed, and returns whether it was not before.
fn insert_observed<S: 'static>(world: &mut World) -> bool {
    world
        .get_resource_or_init::<Observed>()
        .0
        .insert(TypeId::of::<S>())
}

/// Queues the node whenever the state component `S` is inserted on
/// or removed from it, once however many rules read it. The states
/// this crate sets itself are also updated from picking.
fn watch_state<S: Component>(world: &mut World, node: Entity) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    if entity.contains::<Watched<S>>() {
        return;
    }
    let state = TypeId::of::<S>();
    let follows_pointer = state == TypeId::of::<Hovered>()
        || state == TypeId::of::<Pressed>();
    // Before the node is watched: `sync_hover` would remove a state
    // the node was spawned with.
    if follows_pointer && !entity.contains::<PickingHovered>() {
        entity.insert(PickingHovered::default());
    }
    entity.insert(Watched::<S>(PhantomData));
    if insert_observed::<S>(world) {
        world.add_observer(state_inserted::<S>);
        world.add_observer(state_removed::<S>);
        if state == TypeId::of::<Focused>() {
            world.add_observer(focus_gained);
            world.add_observer(focus_lost);
        }
        if follows_pointer && insert_observed::<PointerStates>(world)
        {
            world.add_observer(sync_hover);
            world.add_observer(press);
            world.add_observer(release);
        }
    }
    if state == TypeId::of::<Entering>() {
        crate::leave::enter(world, node);
    }
}

/// The state of a node with the component `S`, for rules to depend
/// on. See [`StateExt::when`].
pub struct State<S>(PhantomData<fn() -> S>);

impl<S: Component> Condition<Bevy> for State<S> {
    fn holds(world: &World, node: Entity) -> bool {
        world
            .get_entity(node)
            .is_ok_and(|entity| entity.contains::<S>())
    }

    fn watch(world: &mut World, node: Entity) {
        watch_state::<S>(world, node);
    }
}

/// What any view can be given state rules with.
pub trait StateExt: Sized {
    /// This view, with the rules `rules` sets applying while its root
    /// node has the component `S`: on the root they override its call
    /// site, and on a view under it they set what its call site left
    /// unset. See [`Cx::when`].
    ///
    /// ```ignore
    /// label("Grab").when::<Dragging, _>(|cx: &mut Cx<Bevy, Theme>| {
    ///     cx.set::<Label>(|l, _| l.tone(Tone::Accent));
    /// })
    /// ```
    fn when<S: Component, F>(
        self,
        rules: F,
    ) -> When<Self, F, State<S>> {
        self.when_in::<State<S>, F>(rules)
    }

    /// This view, animating in from what `hidden_rules` sets and out
    /// to it again: `hidden_rules` applies while it is [`Entering`]
    /// and while it is [`Leaving`](crate::Leaving). It needs a transition to move,
    /// and, to leave at all, a `keyed` or `each` with a presence to
    /// drop it.
    ///
    /// ```ignore
    /// line(name).appear(hidden).transition(T::expand)
    /// ```
    #[allow(clippy::type_complexity)]
    fn appear<T: 'static>(
        self,
        hidden_rules: fn(&mut Cx<'_, Bevy, T>),
    ) -> When<
        When<Self, fn(&mut Cx<'_, Bevy, T>), State<Entering>>,
        fn(&mut Cx<'_, Bevy, T>),
        State<crate::Leaving>,
    > {
        self.when::<Entering, _>(hidden_rules)
            .when::<crate::Leaving, _>(hidden_rules)
    }
}

impl<V> StateExt for V {}

/// Where a view is while out of sight, for [`StateExt::appear`]:
/// every element in it transparent, at its size.
pub fn hidden<T: 'static>(cx: &mut Cx<'_, Bevy, T>) {
    cx.set::<crate::Visual>(|visual, _| visual.opacity(0.0));
}

/// A rule an element writes on itself, as the block of a
/// [`StateExt::when`].
pub fn own<V: Styled, T: 'static>(
    rule: impl Fn(V, &T) -> V + Send + Sync + 'static,
) -> impl FnOnce(&mut Cx<'_, Bevy, T>) {
    move |cx| cx.set::<V>(rule)
}

/// An element `E` built as `view`, with `rule` restyling it while its
/// node has the component `S`, under the theme `T`. See the `when`
/// of [`Label`](crate::views::Label), [`Frame`](crate::views::Frame)
/// and [`Icon`](crate::views::Icon).
///
/// It has a `when` of its own, accepting a rule for `E` again, so
/// rules chain: `label(x).when::<A, _>(a).when::<B, _>(b)`. The one
/// written later takes precedence while both apply.
pub struct OwnWhen<E, V, S, R, T> {
    view: V,
    rule: R,
    marker: PhantomData<fn(E, &T) -> S>,
}

impl<E, V, S, R, T> OwnWhen<E, V, S, R, T> {
    pub(crate) fn new(view: V, rule: R) -> Self {
        Self {
            view,
            rule,
            marker: PhantomData,
        }
    }

    /// This, with `rule` restyling the element too while its node
    /// has the component `S2`.
    pub fn when<S2, R2>(self, rule: R2) -> OwnWhen<E, Self, S2, R2, T>
    where
        R2: Fn(E, &T) -> E + Send + Sync + 'static,
    {
        OwnWhen::new(self, rule)
    }
}

impl<E, V, S, R, T> View<Bevy, T> for OwnWhen<E, V, S, R, T>
where
    E: Styled,
    V: View<Bevy, T>,
    S: Component,
    R: Fn(E, &T) -> E + Send + Sync + 'static,
    T: 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        cx.scope(|cx| {
            cx.when::<State<S>>(|cx| cx.set::<E>(self.rule));
            self.view.build(cx)
        })
    }
}

/// An inherent `when` for an element, accepting one rule for the
/// element itself instead of a block.
macro_rules! own_when {
    ($element:ty) => {
        impl $element {
            /// This element, with `rule` restyling it while its node
            /// has the component `S`. It overrides the call site.
            pub fn when<S, T>(
                self,
                rule: impl Fn(Self, &T) -> Self + Send + Sync + 'static,
            ) -> $crate::state::OwnWhen<
                Self,
                Self,
                S,
                impl Fn(Self, &T) -> Self + Send + Sync + 'static,
                T,
            > {
                $crate::state::OwnWhen::new(self, rule)
            }
        }
    };
}

pub(crate) use own_when;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use bevy::app::App;
    use bevy::color::Color;
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::relationship::RelationshipTarget;
    use bevy::ecs::resource::Resource;
    use bevy::text::{FontSize, TextColor, TextFont};
    use bevy::time::{TimePlugin, TimeUpdateStrategy};
    use fynix::{Curve, ScopedExt};
    use motiongfx_interp::interpolation::Interpolation;

    use super::*;
    use crate::tokens::{MotionTokens, TextTokens, Tone};
    use crate::transition::{BevyMarker, ReducedMotion};
    use crate::views::{BehaviorExt, Label, label, row};
    use crate::{
        AnyView, FynixPlugin, Theme, ViewExt, derived, every_frame,
        keyed, mount, resource,
    };

    struct Test;

    impl TextTokens for Test {
        fn tone(&self, tone: Tone) -> Color {
            match tone {
                Tone::Body => Color::BLACK,
                Tone::Dim | Tone::Faint => DIM,
                Tone::Accent
                | Tone::OnAccent
                | Tone::Critical
                | Tone::Success
                | Tone::Merged
                | Tone::Warning
                | Tone::Info
                | Tone::Attention
                | Tone::Reference
                | Tone::Neutral
                | Tone::OnSolid
                | Tone::SuccessText
                | Tone::MergedText
                | Tone::WarningText => Color::WHITE,
            }
        }

        fn body_size(&self) -> f32 {
            14.0
        }

        fn small_size(&self) -> f32 {
            11.0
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

    impl crate::tokens::SpacingTokens for Test {
        fn gap(&self) -> f32 {
            0.0
        }

        fn row_height(&self) -> f32 {
            20.0
        }

        fn radius(&self) -> f32 {
            0.0
        }
    }

    const BLACK: Color = Color::BLACK;
    const DIM: Color = Color::srgb(0.2, 0.2, 0.2);

    /// Halfway from black to white.
    fn halfway() -> Color {
        blend(&BLACK, &Color::WHITE, 0.5)
    }

    fn blend(from: &Color, to: &Color, t: f32) -> Color {
        <Color as Interpolation<BevyMarker>>::interp(from, to, t)
    }

    #[derive(Component)]
    struct Selected;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((TimePlugin, FynixPlugin::<Test>::default()))
            .insert_resource(Theme(Test))
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                Duration::from_millis(50),
            ));
        // The first update only starts the clock.
        app.update();
        app
    }

    fn color(app: &App, node: Entity) -> Color {
        app.world().get::<TextColor>(node).expect("a label").0
    }

    fn accent(label: Label, _: &Test) -> Label {
        label.tone(Tone::Accent)
    }

    fn hover(app: &mut App, node: Entity, on: bool) {
        let mut node = app.world_mut().entity_mut(node);
        if on {
            node.insert(Hovered);
        } else {
            node.remove::<Hovered>();
        }
    }

    fn children(app: &App, node: Entity) -> Vec<Entity> {
        app.world()
            .get::<Children>(node)
            .map(|children| children.iter().collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_state_rule_overrides_the_call_site_and_a_binding() {
        let mut app = app();
        let fixed = mount::<Test>(
            app.world_mut(),
            label("x").tone(Tone::Dim).when::<Hovered, _>(accent),
        );
        let bound = mount::<Test>(
            app.world_mut(),
            label("x")
                .tone(derived(|_| Tone::Dim).when(every_frame()))
                .when::<Hovered, _>(accent),
        );
        hover(&mut app, fixed, true);
        hover(&mut app, bound, true);
        app.update();

        assert_eq!(color(&app, fixed), Color::WHITE);
        assert_eq!(color(&app, bound), Color::WHITE);

        hover(&mut app, bound, false);
        app.update();
        assert_eq!(
            color(&app, bound),
            DIM,
            "and the binding is back"
        );
    }

    #[test]
    fn a_state_rule_on_a_composite_reaches_the_labels_in_it() {
        let mut app = app();
        let root = mount::<Test>(
            app.world_mut(),
            row((label("lit"), label("kept").tone(Tone::Dim)))
                .when::<Hovered, _>(|cx: &mut Cx<Bevy, Test>| {
                    cx.set::<Label>(accent);
                }),
        );
        let [accented, opted_out] = children(&app, root)[..] else {
            panic!("two labels");
        };

        hover(&mut app, root, true);
        app.update();

        assert_eq!(color(&app, accented), Color::WHITE);
        assert_eq!(
            color(&app, opted_out),
            DIM,
            "its call site opts out"
        );

        hover(&mut app, root, false);
        app.update();
        assert_eq!(color(&app, accented), BLACK);
    }

    #[test]
    fn a_label_under_the_hovered_node_does_not_need_its_own_hover() {
        let mut app = app();
        let root = mount::<Test>(
            app.world_mut(),
            row((label("x"),)).when::<Hovered, _>(
                |cx: &mut Cx<Bevy, Test>| cx.set::<Label>(accent),
            ),
        );
        let child = children(&app, root)[0];

        hover(&mut app, child, true);
        app.update();

        assert_eq!(color(&app, child), BLACK, "read on the row");
    }

    #[test]
    fn a_set_rule_still_fills_under_a_state_rule() {
        let mut app = app();
        let root = mount::<Test>(
            app.world_mut(),
            AnyView::<Bevy, Test>::new(|cx| {
                let root = cx.spawn();
                cx.under(root, |cx| {
                    cx.set::<Label>(|l, _| l.size(20.0));
                    cx.build(label("x").when::<Hovered, _>(accent));
                });
                root
            }),
        );
        let node = children(&app, root)[0];
        hover(&mut app, node, true);
        app.update();

        assert_eq!(color(&app, node), Color::WHITE);
        let size =
            app.world().get::<TextFont>(node).unwrap().font_size;
        assert_eq!(size, FontSize::Px(20.0));
    }

    #[test]
    fn a_transition_reaches_its_target_over_the_curve() {
        let mut app = app();
        let node = mount::<Test>(
            app.world_mut(),
            label("x")
                .when::<Hovered, _>(accent)
                .transition(Test::interact),
        );

        hover(&mut app, node, true);
        app.update();
        assert_eq!(color(&app, node), halfway(), "50ms of 100ms");

        app.update();
        assert_eq!(color(&app, node), Color::WHITE);

        app.update();
        assert_eq!(color(&app, node), Color::WHITE, "and stays");
    }

    #[test]
    fn a_transition_follows_a_bound_prop() {
        let mut app = app();
        app.insert_resource(Selection(Tone::Body));
        let node = mount::<Test>(
            app.world_mut(),
            label("x")
                .tone(resource::<Selection, _>(|selection| {
                    selection.0
                }))
                .transition(Test::interact),
        );

        app.world_mut().resource_mut::<Selection>().0 = Tone::Accent;
        app.update();

        assert_eq!(color(&app, node), halfway());
    }

    #[derive(Resource)]
    struct Selection(Tone);

    #[test]
    fn reduced_motion_finishes_a_transition_in_progress() {
        let mut app = app();
        let node = mount::<Test>(
            app.world_mut(),
            label("x")
                .when::<Hovered, _>(accent)
                .transition(Test::interact),
        );
        hover(&mut app, node, true);
        app.update();
        assert_eq!(color(&app, node), halfway());

        app.insert_resource(ReducedMotion(true));
        app.update();

        assert_eq!(color(&app, node), Color::WHITE);
    }

    /// The name of what is shown, and its tone.
    #[derive(Resource)]
    struct Shown(&'static str, Tone);

    #[test]
    fn a_changed_identity_skips_the_transitions_in_its_view() {
        let mut app = app();
        app.insert_resource(Shown("a", Tone::Body));
        let root = mount::<Test>(
            app.world_mut(),
            row((label("x")
                .tone(resource::<Shown, _>(|shown| shown.1))
                .transition(Test::interact),))
            .identity(resource::<Shown, _>(|shown| shown.0)),
        );
        let node = children(&app, root)[0];

        app.insert_resource(Shown("a", Tone::Accent));
        app.update();
        assert_eq!(color(&app, node), halfway(), "a changed");

        app.insert_resource(Shown("b", Tone::Accent));
        app.update();
        assert_eq!(color(&app, node), Color::WHITE, "b is white");

        app.insert_resource(Shown("c", Tone::Body));
        app.update();
        assert_eq!(color(&app, node), BLACK, "c is black");

        app.insert_resource(Shown("c", Tone::Accent));
        app.update();
        assert_eq!(color(&app, node), halfway(), "c changed");
    }

    #[test]
    fn a_changed_identity_replaces_what_is_keyed_in_its_view_at_once()
    {
        let mut app = app();
        app.insert_resource(Shown("a", Tone::Body));
        let name = || resource::<Shown, _>(|shown| shown.0);
        let root = mount::<Test>(
            app.world_mut(),
            keyed(name(), |name| {
                label(*name)
                    .appear::<Test>(hidden)
                    .transition(Test::interact)
                    .boxed()
            })
            .presence(Test::interact)
            .identity(name()),
        );
        for _ in 0..4 {
            app.update();
        }
        let old = children(&app, root);

        app.insert_resource(Shown("b", Tone::Body));
        app.update();

        let new = children(&app, root);
        assert_eq!(new.len(), 1);
        assert_ne!(new, old);
        assert_eq!(color(&app, new[0]), BLACK, "opaque");
    }

    #[test]
    fn views_share_the_observers_of_their_states() {
        let mut app = app();
        let view = || {
            label("x")
                .when::<Hovered, _>(accent)
                .when::<Selected, _>(accent)
        };
        let first = mount::<Test>(app.world_mut(), view());
        let before = app.world().entities().count_spawned();
        let second = mount::<Test>(app.world_mut(), view());
        app.update();

        assert_eq!(
            app.world().entities().count_spawned(),
            before + 1,
            "the second label is all that was spawned"
        );
        hover(&mut app, second, true);
        app.update();
        assert_eq!(color(&app, first), BLACK);
        assert_eq!(color(&app, second), Color::WHITE);
    }

    #[test]
    fn the_pointer_is_followed_beside_a_rule_for_its_component() {
        let mut app = app();
        let of_picking = mount::<Test>(
            app.world_mut(),
            label("x").when::<PickingHovered, _>(accent),
        );
        let hovered = mount::<Test>(
            app.world_mut(),
            label("x").when::<Hovered, _>(accent),
        );
        for node in [of_picking, hovered] {
            let mut node = app.world_mut().entity_mut(node);
            node.insert(PickingHovered(true));
        }
        app.update();
        assert_eq!(color(&app, of_picking), Color::WHITE);
        assert_eq!(color(&app, hovered), Color::WHITE);
    }

    #[test]
    fn inserting_and_removing_a_state_re_applies_its_rule() {
        let mut app = app();
        let node = mount::<Test>(
            app.world_mut(),
            label("x").when::<Selected, _>(accent),
        );

        app.world_mut().entity_mut(node).insert(Selected);
        assert_eq!(
            app.world().resource::<DirtyNodes>().0,
            vec![node],
            "the insert observer queued the node"
        );
        app.update();
        assert_eq!(color(&app, node), Color::WHITE);
        assert!(app.world().resource::<DirtyNodes>().0.is_empty());

        app.world_mut().entity_mut(node).remove::<Selected>();
        assert_eq!(
            app.world().resource::<DirtyNodes>().0,
            vec![node]
        );
        app.update();
        assert_eq!(color(&app, node), BLACK);
    }

    #[test]
    fn a_node_read_by_many_rules_is_queued_once() {
        let mut app = app();
        let root = mount::<Test>(
            app.world_mut(),
            row((label("a"), label("b"))).when::<Selected, _>(
                |cx: &mut Cx<Bevy, Test>| cx.set::<Label>(accent),
            ),
        );

        app.world_mut().entity_mut(root).insert(Selected);

        assert_eq!(
            app.world().resource::<DirtyNodes>().0,
            vec![root]
        );
    }
}
