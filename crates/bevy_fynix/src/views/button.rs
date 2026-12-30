//! A clickable [`Frame`] around one content view.
//!
//! Like a [`Stack`](super::Stack), it contains its frame and accepts the
//! frame's props through [`FrameProps`]. Everything else is rules:
//! its defaults (fill, radius, centred content, hover and pressed
//! fills and a transition) are defaults for its root frame alone, so
//! an app's `set::<Frame>` and a call site's
//! `.when::<Hovered, _>(..)` both override them, and none of them
//! apply to the content.
//!
//! The looks a button comes in are rule bundles, applied with
//! `.rules(..)`. Each sets a resting, a hovered and a pressed look
//! from the theme's tokens, and transitions between them over
//! [`MotionTokens::interact`]:
//!
//! | Bundle | Look |
//! |---|---|
//! | [`ghost`] | no surface until the pointer is on it |
//! | [`tint`] | no surface; the content turns accent on hover |
//! | [`icon_button`] | a square, row-high tint for an icon |
//! | [`primary`] | an accent fill with content on accent |
//! | [`danger`] | critical content on the usual surface |
//! | [`menu_bar`] | full height and square, for a menu bar |
//! | [`segment`] | a square, growing part of a row of options |
//!
//! For a look of your own, build a [`Style`] and apply its
//! [`bundle`](Style::bundle).

use bevy::app::App;
use bevy::asset::Handle;
use bevy::color::Color;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::lifecycle::{Add, Insert};
use bevy::ecs::observer::On;
use bevy::ecs::query::With;
use bevy::ecs::system::{Commands, Query};
use bevy::image::Image;
use bevy::picking::Pickable;
use bevy::ui::{AlignItems, JustifyContent, UiRect, percent, px};
use bevy::ui_widgets::Button as ButtonBehavior;
use bevy::window::SystemCursorIcon;

use crate::cursor::EntityCursor;
use crate::style::{Style, style};
use crate::tokens::{
    MotionTokens, SpacingTokens, SurfaceTokens, TextTokens, Tone,
};
use crate::views::frame::{Frame, FrameProps};
use crate::views::icon::icon;
use crate::{Bevy, Cx, ScopedExt, Styled, View};

pub struct Button<C> {
    pub frame: Frame,
    pub content: C,
}

pub fn button<C>(content: C) -> Button<C> {
    Button {
        frame: Frame::unset(),
        content,
    }
}

/// A button's defaults, for its root frame alone.
fn defaults<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    surface::<T>(
        |theme| theme.fill(),
        |theme| theme.hover(),
        |theme| theme.pressed(),
    )
    .frame(|frame, theme| {
        frame
            .radius(theme.radius())
            .justify(JustifyContent::Center)
            .align(AlignItems::Center)
    })
    .apply(cx);
}

/// A root frame filled with `rest`, `hover` while the pointer is on
/// it and `pressed` while a button is down, transitioning between
/// them.
fn surface<T>(
    rest: fn(&T) -> Color,
    hover: fn(&T) -> Color,
    pressed: fn(&T) -> Color,
) -> Style<T>
where
    T: MotionTokens + 'static,
{
    style()
        .fill(rest)
        .hovered(|s| s.fill(hover))
        .pressed(|s| s.fill(pressed))
        .transition(T::interact)
}

/// A surface that is not there, under the pointer or not.
fn transparent<T>(_: &T) -> Color {
    Color::NONE
}

/// A surface that lights up under the pointer and deepens when
/// pressed, but is not there at rest.
fn ghostly<T>() -> Style<T>
where
    T: SurfaceTokens + MotionTokens + 'static,
{
    surface::<T>(
        transparent,
        |theme| theme.hover(),
        |theme| theme.pressed(),
    )
}

/// The padding along a strip of buttons, twice the theme's gap.
fn horizontal_padding<T: SpacingTokens>(theme: &T) -> f32 {
    theme.gap() * 2.0
}

/// A button with no surface until the pointer is on it, then a
/// hover surface, and a deeper one while pressed. Padded, with the
/// theme's radius. Apply with `.rules(ghost)`.
pub fn ghost<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    ghostly::<T>()
        .frame(|frame, theme| {
            frame
                .padding(UiRect::axes(
                    px(horizontal_padding(theme)),
                    px(theme.gap()),
                ))
                .radius(theme.radius())
        })
        .apply(cx);
}

/// A button with no surface at all, resting, hovered or pressed.
/// Every [`Label`](super::Label) and [`Icon`](super::Icon) in it
/// turns [`Tone::Accent`] while the pointer is on it, and
/// [`Tone::Dim`] while pressed. Apply with `.rules(tint)`.
pub fn tint<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + MotionTokens + 'static,
{
    tint_to(Tone::Accent)(cx);
}

/// The [`tint`] look turning its content `hover` under the pointer,
/// such as [`Tone::Critical`] for what removes something. Apply with
/// `.rules(tint_to(hover))`.
pub fn tint_to<T>(
    hover: Tone,
) -> impl FnOnce(&mut Cx<'_, Bevy, T>) + Send + Sync + 'static
where
    T: SurfaceTokens + MotionTokens + 'static,
{
    ghostly::<T>()
        .hovered(move |s| s.fill(transparent).tone(hover))
        .pressed(|s| s.fill(transparent).tone(Tone::Dim))
        .bundle()
}

/// A square button, a theme row on each side, for one icon. It only
/// tints: no surface at rest, hovered or pressed, and a dim icon at
/// rest, a body icon under the pointer and an accent icon while
/// pressed. Apply with `.rules(icon_button)`.
pub fn icon_button<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    style::<T>()
        .fill(transparent)
        .frame(|frame, theme| {
            frame
                .width(px(theme.row_height()))
                .height(px(theme.row_height()))
                .padding(UiRect::ZERO)
                .radius(theme.radius())
        })
        .tone(Tone::Dim)
        .hovered(|s| s.fill(transparent).tone(Tone::Body))
        .pressed(|s| s.fill(transparent).tone(Tone::Accent))
        .transition(T::interact)
        .apply(cx);
}

/// The button to press: an accent fill, drawn on with
/// [`Tone::OnAccent`], lighter under the pointer and darker while
/// pressed. Padded, with the theme's radius. Apply with
/// `.rules(primary)`.
pub fn primary<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    surface::<T>(
        |theme| theme.accent(),
        |theme| theme.accent_hover(),
        |theme| theme.accent_pressed(),
    )
    .frame(|frame, theme| {
        frame
            .padding(UiRect::axes(
                px(horizontal_padding(theme)),
                px(theme.gap()),
            ))
            .radius(theme.radius())
    })
    .tone(Tone::OnAccent)
    .apply(cx);
}

/// A button for a destructive action: its content in
/// [`Tone::Critical`] on the usual surfaces, hovered and pressed.
/// Padded, with the theme's radius. Apply with `.rules(danger)`.
pub fn danger<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    surface::<T>(
        |theme| theme.fill(),
        |theme| theme.hover(),
        |theme| theme.pressed(),
    )
    .frame(|frame, theme| {
        frame
            .padding(UiRect::axes(
                px(horizontal_padding(theme)),
                px(theme.gap()),
            ))
            .radius(theme.radius())
    })
    .tone(Tone::Critical)
    .apply(cx);
}

/// A button for a menu bar: no resting surface, the height of its
/// parent, square corners and horizontal padding, lighting up under
/// the pointer and deepening when pressed. Apply with
/// `.rules(menu_bar)`.
pub fn menu_bar<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    ghostly::<T>()
        .frame(|frame, theme| {
            frame.height(percent(100.0)).radius(0.0).padding(
                UiRect::axes(px(horizontal_padding(theme)), px(0.0)),
            )
        })
        .apply(cx);
}

/// A button for a row of exclusive options: a full row high, square,
/// and growing to share the row. It lights up and deepens like any
/// button while not `active`. While `active` it is filled with the
/// theme's accent, drawn on with [`Tone::OnAccent`], and does not
/// change under the pointer or when pressed. Apply with
/// `.rules(segment(active))`.
pub fn segment<T>(
    active: bool,
) -> impl FnOnce(&mut Cx<'_, Bevy, T>) + Send + Sync + 'static
where
    T: SurfaceTokens + SpacingTokens + MotionTokens + 'static,
{
    let look = if active {
        surface::<T>(
            |theme| theme.accent(),
            |theme| theme.accent(),
            |theme| theme.accent(),
        )
        .tone(Tone::OnAccent)
    } else {
        surface::<T>(
            |theme| theme.fill(),
            |theme| theme.hover(),
            |theme| theme.pressed(),
        )
    };
    look.frame(|frame, theme| {
        frame.height(px(theme.row_height())).radius(0.0).grow(1.0)
    })
    .bundle()
}

impl<C> FrameProps for Button<C> {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// A button of one icon in the [`tint`] look, padded by half the
/// theme's gap: for an action that sits beside content, such as
/// adding to a list or closing a tab. Its frame styles the button.
pub struct TintedIcon {
    pub frame: Frame,
    image: Handle<Image>,
    hover: Tone,
    size: Option<f32>,
}

/// A [`TintedIcon`] showing `image`.
pub fn tinted_icon(image: Handle<Image>) -> TintedIcon {
    TintedIcon {
        frame: Frame::unset(),
        image,
        hover: Tone::Accent,
        size: None,
    }
}

impl TintedIcon {
    /// The tone the icon turns under the pointer, accent when unset.
    pub fn hover(mut self, hover: Tone) -> Self {
        self.hover = hover;
        self
    }

    /// The length of the icon's sides, the icon's own default when
    /// unset.
    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }
}

impl FrameProps for TintedIcon {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

impl<T> View<Bevy, T> for TintedIcon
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
        let glyph = icon(self.image);
        let glyph = match self.size {
            Some(size) => glyph.size(size),
            None => glyph,
        };
        let mut button = button(glyph);
        button.frame = self.frame;
        let padded = style::<T>()
            .frame(|frame, theme| {
                frame.padding(UiRect::all(px(theme.gap() / 2.0)))
            })
            .bundle();
        cx.build(button.rules(tint_to(self.hover)).rules(padded))
    }
}

impl<T, C> View<Bevy, T> for Button<C>
where
    T: SurfaceTokens
        + SpacingTokens
        + MotionTokens
        + Send
        + Sync
        + 'static,
    C: View<Bevy, T>,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        cx.scope(|cx| {
            cx.defaults(|cx| cx.root(defaults));
            let node = cx.build(self.frame);
            cx.world.entity_mut(node).insert((
                ButtonBehavior,
                SinglePickTarget,
                EntityCursor(SystemCursorIcon::Pointer),
            ));
            cx.under(node, |cx| cx.build(self.content));
            node
        })
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(ignore_under_buttons);
    app.add_observer(ignore_under_new_buttons);
}

/// On a button's root: the button is picked as a whole, and no node
/// under it is pickable. A press and its release have to hit the same
/// entity to click, and a finger that shifts a point between a
/// button's icon and its padding would otherwise hit one on the press
/// and the other on the release.
#[derive(Component)]
struct SinglePickTarget;

/// On a node made unpickable because it is under a button, so a
/// button that becomes a target of its own can be pickable again.
#[derive(Component)]
struct IgnoredUnderButton;

/// Inserts [`Pickable::IGNORE`] on each node parented under a
/// [`SinglePickTarget`] button, including nodes a `keyed` or `each`
/// builds after the button. A button under another button, such as a
/// tab's close cross, is a pick target of its own and stays pickable
/// with what is under it.
fn ignore_under_buttons(
    added: On<Add<ChildOf>>,
    parents: Query<&ChildOf>,
    pick_targets: Query<(), With<SinglePickTarget>>,
    mut commands: Commands,
) {
    let node = added.event_target();
    if pick_targets.contains(node) {
        return;
    }
    let under = parents
        .iter_ancestors(node)
        .any(|ancestor| pick_targets.contains(ancestor));
    if under {
        commands
            .entity(node)
            .insert((IgnoredUnderButton, Pickable::IGNORE));
    }
}

/// As [`ignore_under_buttons`], for the children a button already has
/// when it becomes a [`SinglePickTarget`]: a button is added to its
/// parent before the target is put on it, so `Add<ChildOf>` fires too
/// early for its own content. Nodes under a nested button are left to
/// that button.
fn ignore_under_new_buttons(
    insert: On<Insert<SinglePickTarget>>,
    children: Query<&Children>,
    pick_targets: Query<(), With<SinglePickTarget>>,
    ignored: Query<(), With<IgnoredUnderButton>>,
    mut commands: Commands,
) {
    let root = insert.event_target();
    // A nested button is added under its parent before it becomes a
    // target, so it was made unpickable; it is a target of its own.
    // A top-level button keeps any `Pickable` its caller gave it.
    if ignored.contains(root) {
        commands
            .entity(root)
            .remove::<(IgnoredUnderButton, Pickable)>();
    }
    let mut stack: Vec<Entity> = children
        .get(root)
        .map(|c: &Children| c.iter().copied().collect::<Vec<_>>())
        .unwrap_or_default();
    while let Some(node) = stack.pop() {
        if pick_targets.contains(node) {
            continue;
        }
        commands
            .entity(node)
            .insert((IgnoredUnderButton, Pickable::IGNORE));
        if let Ok(kids) = children.get(node) {
            stack.extend(kids.iter().copied());
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::{App, PreUpdate};
    use bevy::color::{Color, Luminance};
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::lifecycle::Remove;
    use bevy::ecs::observer::On;
    use bevy::ecs::resource::Resource;
    use bevy::ecs::system::ResMut;
    use bevy::picking::backend::HitData;
    use bevy::picking::hover::{HoverMap, update_is_hovered};
    use bevy::picking::pointer::PointerId;
    use bevy::text::{FontSize, TextFont};
    use bevy::ui::{BackgroundColor, Node, Val};
    use motiongfx_interp::interpolation::Interpolation;

    use super::*;
    use crate::state::{Hovered, Pressed};
    use crate::tests::{self, Plain};
    use crate::transition::BevyMarker;
    use crate::views::{BehaviorExt, Label, label};
    use crate::{AnyView, ScopedExt, StateExt, mount};

    const HOVER: Color = Color::srgb(0.3, 0.3, 0.3);
    const ACCENT: Color = Color::srgb(0.9, 0.5, 0.1);
    const ON_ACCENT: Color = Color::srgb(0.1, 0.1, 0.1);

    /// How many times [`Hovered`] was removed from a node.
    #[derive(Resource, Default)]
    struct HoverRemovals(usize);

    fn app() -> App {
        let mut app = tests::app_with(Plain {
            accent: Some(ACCENT),
            accent_tone: Some(ACCENT),
            on_accent: Some(ON_ACCENT),
            ..Plain::default()
        });
        app.init_resource::<HoverRemovals>()
            .add_systems(PreUpdate, update_is_hovered)
            .add_observer(
                |_: On<Remove<Hovered>>,
                 mut releases: ResMut<HoverRemovals>| {
                    releases.0 += 1;
                },
            );
        app
    }

    fn fill(app: &App, node: Entity) -> Color {
        app.world().get::<BackgroundColor>(node).unwrap().0
    }

    fn blend(from: Color, to: Color, t: f32) -> Color {
        <Color as Interpolation<BevyMarker>>::interp(&from, &to, t)
    }

    fn hover(app: &mut App, node: Entity, on: bool) {
        let mut node = app.world_mut().entity_mut(node);
        if on {
            node.insert(Hovered);
        } else {
            node.remove::<Hovered>();
        }
    }

    /// Sets the hover map to the mouse over `entity` alone, then runs
    /// an update.
    fn point_at(app: &mut App, entity: Option<Entity>) {
        let mut map = HoverMap::default();
        if let Some(entity) = entity {
            let hit =
                HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
            map.0
                .entry(PointerId::Mouse)
                .or_default()
                .insert(entity, hit);
        }
        app.insert_resource(map);
        app.update();
    }

    fn hovered(app: &App, node: Entity) -> bool {
        app.world().get::<Hovered>(node).is_some()
    }

    #[test]
    fn a_call_site_state_rule_overrides_the_default_hover_fill() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).when::<Hovered, _>(
                |cx: &mut Cx<Bevy, Plain>| {
                    cx.set::<Frame>(|f, _| f.fill(Color::WHITE));
                },
            ),
        );

        hover(&mut app, node, true);
        app.update();
        app.update();

        assert_eq!(fill(&app, node), Color::WHITE);
    }

    #[test]
    fn a_call_site_fill_is_the_resting_fill() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).fill(Color::BLACK),
        );
        assert_eq!(fill(&app, node), Color::BLACK);

        hover(&mut app, node, true);
        app.update();
        app.update();
        assert_eq!(fill(&app, node), HOVER);

        hover(&mut app, node, false);
        app.update();
        app.update();
        assert_eq!(fill(&app, node), Color::BLACK);
    }

    #[test]
    fn a_hovered_child_keeps_the_button_hovered() {
        let mut app = app();
        let node =
            mount::<Plain>(app.world_mut(), button(label("x")));
        let child = app.world().get::<Children>(node).unwrap()[0];

        point_at(&mut app, Some(child));
        assert!(hovered(&app, node));

        // From the label to the padding and back, the way the
        // pointer crosses the button.
        point_at(&mut app, Some(node));
        assert!(hovered(&app, node));
        point_at(&mut app, Some(child));
        assert!(hovered(&app, node));
        assert_eq!(app.world().resource::<HoverRemovals>().0, 0);
        assert_eq!(fill(&app, node), HOVER);

        point_at(&mut app, None);
        assert!(!hovered(&app, node));
        assert_eq!(app.world().resource::<HoverRemovals>().0, 1);
    }

    /// Hovers `node`, or removes the hover, and runs the transition
    /// out.
    fn set_hovered_and_update(app: &mut App, node: Entity, on: bool) {
        hover(app, node, on);
        app.update();
        app.update();
    }

    fn pressed_fill() -> Color {
        Plain::default().pressed()
    }

    /// Hovers `node`, and presses a button on it, as requested,
    /// and runs the transitions out.
    fn set_pointer_state(
        app: &mut App,
        node: Entity,
        over: bool,
        down: bool,
    ) {
        hover(app, node, over);
        tests::press(app, node, down);
        app.update();
        app.update();
    }

    #[test]
    fn moving_the_pointer_off_releases_the_button() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).rules(ghost),
        );

        point_at(&mut app, Some(node));
        tests::press(&mut app, node, true);
        app.update();
        app.update();
        assert_eq!(fill(&app, node), pressed_fill());

        point_at(&mut app, None);
        app.update();
        assert!(app.world().get::<Pressed>(node).is_none());
        assert_eq!(fill(&app, node), Color::NONE);
    }

    #[test]
    fn a_press_transitions_from_the_hover_fill_along_the_curve() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).rules(primary),
        );

        set_pointer_state(&mut app, node, true, false);
        tests::press(&mut app, node, true);
        app.update();
        assert_eq!(
            fill(&app, node),
            blend(ACCENT.lighter(0.08), ACCENT.darker(0.1), 0.5),
            "50ms of 100ms from hovered to pressed"
        );
    }

    #[test]
    fn a_call_site_state_rule_overrides_a_bundles() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x"))
                .rules(segment(true))
                .when::<Hovered, _>(|cx: &mut Cx<Bevy, Plain>| {
                    cx.set::<Frame>(|f, _| f.fill(Color::WHITE));
                }),
        );

        set_hovered_and_update(&mut app, node, true);

        assert_eq!(fill(&app, node), Color::WHITE);
    }

    #[test]
    fn set_rules_apply_to_the_frame_and_the_label_inside() {
        let mut app = app();
        let root = mount::<Plain>(
            app.world_mut(),
            AnyView::<Bevy, Plain>::new(|cx| {
                let root = cx.spawn();
                cx.under(root, |cx| {
                    cx.set::<Frame>(|f, _| f.width(px(10.0)));
                    cx.set::<Label>(|l, _| l.size(20.0));
                    cx.build(button(label("x")));
                });
                root
            }),
        );
        let node = app.world().get::<Children>(root).unwrap()[0];

        let ui = app.world().get::<Node>(node).unwrap();
        assert_eq!(ui.width, Val::Px(10.0));
        let content = app.world().get::<Children>(node).unwrap()[0];
        assert_eq!(
            app.world().get::<TextFont>(content).unwrap().font_size,
            FontSize::Px(20.0)
        );
    }

    #[test]
    fn a_node_built_under_a_button_later_is_not_pickable() {
        let mut app = app();
        let root =
            mount::<Plain>(app.world_mut(), button(label("Go")));
        let label = app.world().get::<Children>(root).unwrap()[0];
        let later = app.world_mut().spawn(ChildOf(label)).id();
        app.update();

        for node in [label, later] {
            assert_eq!(
                app.world().get::<Pickable>(node),
                Some(&Pickable::IGNORE)
            );
        }
        assert_eq!(app.world().get::<Pickable>(root), None);
    }

    #[test]
    fn a_button_under_a_button_stays_pickable() {
        let mut app = app();
        let outer = mount::<Plain>(
            app.world_mut(),
            button(button(label("close"))),
        );
        app.update();
        let inner = app.world().get::<Children>(outer).unwrap()[0];
        let text = app.world().get::<Children>(inner).unwrap()[0];

        assert_eq!(app.world().get::<Pickable>(outer), None);
        assert_eq!(app.world().get::<Pickable>(inner), None);
        assert_eq!(
            app.world().get::<Pickable>(text),
            Some(&Pickable::IGNORE)
        );
    }

    #[test]
    fn a_top_level_button_keeps_the_pickable_its_caller_gave_it() {
        let mut app = app();
        let mine = Pickable {
            is_hoverable: false,
            should_block_lower: true,
        };
        let root = mount::<Plain>(
            app.world_mut(),
            button(label("x")).spawned_with(mine),
        );
        app.update();
        assert_eq!(app.world().get::<Pickable>(root), Some(&mine));
    }
}
