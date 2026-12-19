//! The ends of a scroll area fade into what it sits on while there is
//! more to scroll that way: a gradient laid over each end of the
//! area's viewport, from the colour behind it to clear. The rows
//! under it stay whole, letters and all, and only darken or lighten
//! together.
//!
//! The colour behind is read from the nearest ancestor that paints
//! one, and only what can be read exactly is used: an opaque
//! [`BackgroundColor`], or a [`BackgroundGradient`] that runs top to
//! bottom with percent or pixel stops, interpolated in Oklab, sRGB
//! or linear RGB, laid over it. An ancestor whose paint is
//! translucent or is any other gradient ends the search, and the
//! area then shows no fade.

use bevy::app::{App, PostUpdate};
use bevy::color::{Alpha, Color, LinearRgba, Mix, Oklaba, Srgba};
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::lifecycle::Add;
use bevy::ecs::observer::On;
use bevy::ecs::query::{Has, With, Without};
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::{Commands, Query};
use bevy::math::{BVec2, Vec2};
use bevy::picking::Pickable;
use bevy::ui::{
    BackgroundColor, BackgroundGradient, ColorStop, ComputedNode,
    Gradient, IgnoreScroll, InterpolationColorSpace, LinearGradient,
    Node, OverflowAxis, PositionType, UiGlobalTransform, UiSystems,
    Val, ZIndex, px,
};

use super::ScrollGoal;
use crate::backend::Retained;
use crate::views::Stack;

/// A gradient running from an end of a viewport inwards.
type Runs = fn(Vec<ColorStop>) -> LinearGradient;

/// Each end of a viewport: whether it is across the vertical axis,
/// whether it is the far end of that axis, and the gradient that
/// runs from it inwards.
const ENDS: [(bool, bool, Runs); 4] = [
    (true, false, LinearGradient::to_bottom),
    (true, true, LinearGradient::to_top),
    (false, false, LinearGradient::to_right),
    (false, true, LinearGradient::to_left),
];

pub(super) fn plugin(app: &mut App) {
    app.add_observer(add_fade)
        .add_systems(PostUpdate, shade.after(UiSystems::Layout));
}

/// The node over the viewport of the scroll area it is a child of,
/// holding a gradient for each end with more past it. It stays where
/// it is as the area scrolls and is sized to the viewport each
/// frame, after layout.
#[derive(Component)]
#[require(
    Retained,
    // Over the rows, and under a bar.
    ZIndex(1),
    BackgroundGradient,
    Pickable = Pickable::IGNORE,
    IgnoreScroll = IgnoreScroll(BVec2::TRUE),
)]
struct Fade;

/// How the ends of a [`scroll`](crate::views::scroll) area fade into
/// what it sits on while there is more to scroll that way. Only the
/// axes the area scrolls are faded. A scroll area has the default
/// reach to begin with, and [`NoEdgeFade`] turns the fade off, over
/// any `EdgeFade`.
///
/// An end fades into the colour of the nearest of the area and its
/// ancestors that paints one. See the module docs for what is read;
/// with any other paint the end shows no fade. The fade takes effect
/// a frame after the area's layout changes.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct EdgeFade {
    /// How far in from an end of the viewport the fade reaches, in
    /// logical pixels, at most half the viewport.
    pub reach: f32,
}

impl Default for EdgeFade {
    fn default() -> Self {
        Self { reach: 28.0 }
    }
}

/// Marks a scroll area whose ends do not fade.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct NoEdgeFade;

impl<C, X> Stack<C, X> {
    /// This, with the ends of its scroll area fading `reach` logical
    /// pixels in: see [`EdgeFade`].
    pub fn edge_fade(self, reach: f32) -> Stack<C, (X, EdgeFade)> {
        self.with(EdgeFade { reach })
    }

    /// This, with the ends of its scroll area not fading: see
    /// [`NoEdgeFade`].
    pub fn no_edge_fade(self) -> Stack<C, (X, NoEdgeFade)> {
        self.with(NoEdgeFade)
    }
}

fn add_fade(added: On<Add<ScrollGoal>>, mut commands: Commands) {
    commands.spawn((
        Fade,
        Node {
            position_type: PositionType::Absolute,
            left: px(0.0),
            top: px(0.0),
            ..Node::DEFAULT
        },
        ChildOf(added.entity),
    ));
}

/// A scroll area, as the fade reads it.
type Areas<'w, 's> = Query<
    'w,
    's,
    (
        &'static ComputedNode,
        &'static UiGlobalTransform,
        &'static Node,
        &'static EdgeFade,
        Has<NoEdgeFade>,
    ),
    (With<ScrollGoal>, Without<Fade>),
>;

/// What an ancestor paints behind a scroll area, and where.
type Paints<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static BackgroundColor>,
        Option<&'static BackgroundGradient>,
        &'static ComputedNode,
        &'static UiGlobalTransform,
    ),
    Without<Fade>,
>;

/// Where a box sits and what room it leaves, in physical pixels.
struct Placed {
    /// The top left of the box's padding box, relative to the
    /// centre of the box.
    origin: Vec2,
    /// The room inside its border.
    inner: Vec2,
}

fn placed(node: &ComputedNode) -> Placed {
    let size = node.size();
    let border = node.border;
    Placed {
        origin: Vec2::new(border.min_inset.x, border.min_inset.y)
            - size / 2.0,
        inner: size
            - Vec2::new(
                border.min_inset.x + border.max_inset.x,
                border.min_inset.y + border.max_inset.y,
            ),
    }
}

/// The viewport of a scroll area: its padding box less the gutters a
/// bar keeps.
fn viewport(node: &ComputedNode) -> Placed {
    let mut view = placed(node);
    view.inner = (view.inner - node.scrollbar_size).max(Vec2::ZERO);
    view
}

/// Sizes each fade to its area's viewport, and gives it a gradient
/// into the colour behind each end, as strongly as there is more to
/// scroll past the end, up to a whole reach.
fn shade(
    mut fades: Query<
        (&ChildOf, &mut BackgroundGradient, &mut Node),
        With<Fade>,
    >,
    areas: Areas,
    parents: Query<&ChildOf>,
    paints: Paints,
) {
    for (parent, mut gradient, mut node) in &mut fades {
        let parent = parent.parent();
        let Ok((area, at, ui, edge_fade, is_off)) = areas.get(parent)
        else {
            gradient.set_if_neq(BackgroundGradient::default());
            continue;
        };
        if is_off {
            gradient.set_if_neq(BackgroundGradient::default());
            continue;
        }
        let scale = area.inverse_scale_factor();
        let view = viewport(area);
        let size =
            (px(view.inner.x * scale), px(view.inner.y * scale));
        if (node.width, node.height) != size {
            (node.width, node.height) = size;
        }

        let whole = edge_fade.reach / scale;
        // A reach that is not positive and finite fades nothing.
        if !(whole.is_finite() && whole > 0.0) {
            gradient.set_if_neq(BackgroundGradient::default());
            continue;
        }
        let mut layers = Vec::new();
        for (is_vertical, is_far, line) in ENDS {
            let (along, scrolled, content, overflow) = if is_vertical
            {
                (
                    view.inner.y,
                    area.scroll_position.y,
                    area.content_size().y,
                    ui.overflow.y,
                )
            } else {
                (
                    view.inner.x,
                    area.scroll_position.x,
                    area.content_size().x,
                    ui.overflow.x,
                )
            };
            // An axis that does not scroll has nothing past its ends.
            if overflow != OverflowAxis::Scroll {
                continue;
            }
            let past = if is_far {
                content - along - scrolled
            } else {
                scrolled
            };
            let shown = (past / whole).clamp(0.0, 1.0);
            if shown <= 0.0 {
                continue;
            }
            let middle = view.origin + view.inner / 2.0;
            let edge = match (is_vertical, is_far) {
                (true, false) => Vec2::new(middle.x, view.origin.y),
                (true, true) => {
                    Vec2::new(middle.x, view.origin.y + view.inner.y)
                }
                (false, false) => Vec2::new(view.origin.x, middle.y),
                (false, true) => {
                    Vec2::new(view.origin.x + view.inner.x, middle.y)
                }
            };
            let edge = at.affine().transform_point2(edge);
            let Some(ground) =
                ground(parent, edge, &parents, &paints)
            else {
                continue;
            };
            let reach = whole.min(along / 2.0) * scale;
            layers.push(Gradient::Linear(line(vec![
                ColorStop::new(ground.with_alpha(shown), px(0.0)),
                ColorStop::new(ground.with_alpha(0.0), px(reach)),
            ])));
        }
        gradient.set_if_neq(BackgroundGradient(layers));
    }
}

/// The colour at the physical window position `point` of the nearest
/// of `from` and its ancestors to paint one, or `None` when that
/// paint is translucent or cannot be read.
fn ground(
    from: Entity,
    point: Vec2,
    parents: &Query<&ChildOf>,
    paints: &Paints,
) -> Option<Color> {
    for entity in
        core::iter::once(from).chain(parents.iter_ancestors(from))
    {
        let Ok((fill, laid, node, at)) = paints.get(entity) else {
            continue;
        };
        let mut paint = fill.map_or(Color::NONE, |fill| fill.0);
        if let Some(laid) = laid.filter(|laid| !laid.0.is_empty()) {
            let height = node.size().y.max(1.0);
            // The point in the ancestor's own space, which a scale or
            // rotation of the ancestor does not change.
            let local = at.affine().inverse().transform_point2(point);
            let along = (local.y + height / 2.0) / height;
            let sample = sample(
                laid,
                along.clamp(0.0, 1.0),
                height * node.inverse_scale_factor(),
            )?;
            paint = over(sample, paint);
        }
        match paint.alpha() {
            alpha if alpha >= 0.99 => {
                return Some(paint.with_alpha(1.0));
            }
            alpha if alpha <= 0.0 => {}
            _ => return None,
        }
    }
    None
}

/// `top` laid over `under`.
fn over(top: Color, under: Color) -> Color {
    let (top, under) = (Srgba::from(top), Srgba::from(under));
    let alpha = top.alpha + under.alpha * (1.0 - top.alpha);
    if alpha <= 0.0 {
        return Color::NONE;
    }
    let lay = |t: f32, u: f32| {
        (t * top.alpha + u * under.alpha * (1.0 - top.alpha)) / alpha
    };
    Color::from(Srgba::new(
        lay(top.red, under.red),
        lay(top.green, under.green),
        lay(top.blue, under.blue),
        alpha,
    ))
}

/// The colour of `laid` at `along` of its node's height, from 0 at
/// the top to 1, or `None` when it is anything but one gradient
/// running top to bottom, with percent or pixel stops in order, no
/// hints, interpolated in Oklab, sRGB or linear RGB. `height` is the
/// node's, in logical pixels, which pixel stops are measured against.
fn sample(
    laid: &BackgroundGradient,
    along: f32,
    height: f32,
) -> Option<Color> {
    let [Gradient::Linear(line)] = laid.0.as_slice() else {
        return None;
    };
    if (line.angle - LinearGradient::TO_BOTTOM).abs() > 1e-3 {
        return None;
    }
    let stops = line
        .stops
        .iter()
        .map(|stop| stop_at(stop, height))
        .collect::<Option<Vec<_>>>()?;
    if stops.windows(2).any(|pair| pair[0].0 > pair[1].0) {
        return None;
    }
    let (first, last) = (stops.first()?, stops.last()?);
    if along <= first.0 {
        return Some(first.1);
    }
    if along >= last.0 {
        return Some(last.1);
    }
    let pair = stops
        .windows(2)
        .find(|pair| along >= pair[0].0 && along <= pair[1].0)?;
    let share =
        (along - pair[0].0) / (pair[1].0 - pair[0].0).max(1e-6);
    blend(line.color_space, pair[0].1, pair[1].1, share)
}

/// Where `stop` is along the gradient, from 0 to 1, and its colour,
/// or `None` for a stop with no place of its own or a hint.
fn stop_at(stop: &ColorStop, height: f32) -> Option<(f32, Color)> {
    if (stop.hint - 0.5).abs() > 1e-3 {
        return None;
    }
    let at = match stop.point {
        Val::Percent(share) => share / 100.0,
        Val::Px(length) => length / height.max(1.0),
        _ => return None,
    };
    Some((at, stop.color))
}

/// `from` mixed with `to` by `share`, the way a gradient in `space`
/// does, or `None` for a space not read.
fn blend(
    space: InterpolationColorSpace,
    from: Color,
    to: Color,
    share: f32,
) -> Option<Color> {
    Some(match space {
        InterpolationColorSpace::Oklaba => Color::from(
            Oklaba::from(from).mix(&Oklaba::from(to), share),
        ),
        InterpolationColorSpace::Srgba => Color::from(
            Srgba::from(from).mix(&Srgba::from(to), share),
        ),
        InterpolationColorSpace::LinearRgba => Color::from(
            LinearRgba::from(from).mix(&LinearRgba::from(to), share),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::entity::Entity;
    use bevy::ecs::resource::Resource;
    use bevy::ui::widget::Text;
    use bevy::ui::{
        ComputedStackIndex, Overflow, ScrollPosition, UiRect, percent,
    };

    use super::*;
    use crate::scroll::{ScrollbarStyle, ScrollbarVisibility};
    use crate::tests::layout::{laid_out_at, run_frames};
    use crate::tests::{Plain, children};
    use crate::views::{FrameProps, column, frame, label, scroll};
    use crate::{Bevy, View, ViewExt, each, mount, resource};

    fn grey() -> BackgroundGradient {
        BackgroundGradient::from(LinearGradient::to_bottom(vec![
            ColorStop::new(Color::BLACK, percent(0.0)),
            ColorStop::new(Color::WHITE, percent(100.0)),
        ]))
    }

    #[test]
    fn a_gradient_is_read_the_way_it_is_drawn() {
        let red = |color: Color| Srgba::from(color).red;
        let middle = sample(&grey(), 0.5, 100.0).unwrap();
        // Oklab, the default, puts the middle of black to white
        // lighter than the sRGB average.
        assert!((red(middle) - 0.5).abs() > 0.1);
        let mut line = LinearGradient::to_bottom(vec![
            ColorStop::new(Color::BLACK, px(0.0)),
            ColorStop::new(Color::WHITE, px(50.0)),
        ]);
        line.color_space = InterpolationColorSpace::Srgba;
        let laid = BackgroundGradient::from(line);
        assert!(
            (red(sample(&laid, 0.25, 100.0).unwrap()) - 0.5).abs()
                < 0.01
        );
        assert!(red(sample(&laid, 0.9, 100.0).unwrap()) > 0.99);
    }

    #[test]
    fn a_gradient_that_cannot_be_read_is_none() {
        let across = LinearGradient::to_right(vec![
            ColorStop::new(Color::BLACK, percent(0.0)),
            ColorStop::new(Color::WHITE, percent(100.0)),
        ]);
        let automatic = LinearGradient::to_bottom(vec![
            ColorStop::auto(Color::BLACK),
            ColorStop::auto(Color::WHITE),
        ]);
        let mut hued = LinearGradient::to_bottom(vec![
            ColorStop::new(Color::BLACK, percent(0.0)),
            ColorStop::new(Color::WHITE, percent(100.0)),
        ]);
        hued.color_space = InterpolationColorSpace::Hsla;
        for line in [across, automatic, hued] {
            assert!(
                sample(&BackgroundGradient::from(line), 0.5, 100.0)
                    .is_none()
            );
        }
    }

    const BACK: Color = Color::srgb(0.2, 0.4, 0.6);

    fn page_of(
        app: &mut App,
        area: impl View<Bevy, Plain>,
    ) -> (Entity, Entity, Entity) {
        let root = mount::<Plain>(
            app.world_mut(),
            column((area,))
                .fill(BACK)
                .width(px(600.0))
                .height(px(300.0)),
        );
        app.world_mut().resource_mut::<ScrollbarStyle>().visibility =
            ScrollbarVisibility::WhenNeeded;
        let area = children(app, root)[0];
        run_frames(app, 4);
        let fade = app
            .world_mut()
            .query_filtered::<Entity, With<Fade>>()
            .single(app.world())
            .unwrap();
        (root, area, fade)
    }

    /// A 600 by 300 page filled with `BACK`, holding a 200 by 100
    /// area with a 10 margin and 500 by 400 to scroll. Returns the
    /// page, the area and the fade.
    fn page(app: &mut App) -> (Entity, Entity, Entity) {
        page_of(
            app,
            scroll((frame()
                .width(px(500.0))
                .height(px(400.0))
                .shrink(0.0),))
            .width(px(200.0))
            .height(px(100.0))
            .margin(UiRect::all(px(10.0)))
            .gap(0.0),
        )
    }

    /// The width and height of the fade in logical pixels.
    fn size(app: &App, fade: Entity) -> [f32; 2] {
        let node = app.world().get::<Node>(fade).unwrap();
        let logical = |val: Val| match val {
            Val::Px(length) => length,
            other => panic!("not sized: {other:?}"),
        };
        [logical(node.width), logical(node.height)]
    }

    /// The angle and first colour of each gradient the fade holds.
    fn layers(app: &App, fade: Entity) -> Vec<(f32, Color)> {
        app.world()
            .get::<BackgroundGradient>(fade)
            .unwrap()
            .0
            .iter()
            .map(|gradient| {
                let Gradient::Linear(line) = gradient else {
                    panic!("not linear")
                };
                (line.angle, line.stops[0].color)
            })
            .collect()
    }

    fn angles(app: &App, fade: Entity) -> Vec<f32> {
        layers(app, fade)
            .into_iter()
            .map(|(angle, _)| angle)
            .collect()
    }

    fn scroll_to(app: &mut App, area: Entity, x: f32, y: f32) {
        let mut at = app.world_mut().get_mut::<ScrollPosition>(area);
        let at = at.as_mut().unwrap();
        at.x = x;
        at.y = y;
        run_frames(app, 4);
    }

    fn assert_near<const N: usize>(got: [f32; N], want: [f32; N]) {
        assert!(
            got.iter()
                .zip(want)
                .all(|(got, want)| (got - want).abs() < 0.01),
            "{got:?} is not {want:?}"
        );
    }

    #[test]
    fn the_fade_covers_the_viewport_of_a_margined_area() {
        for scale in [1.0, 1.5, 2.0] {
            let mut app = laid_out_at(scale);
            let (_, area, fade) = page(&mut app);
            assert_near(size(&app, fade), [200.0, 100.0]);
            scroll_to(&mut app, area, 100.0, 100.0);
            let corner = |entity| {
                let node = app.world().get::<ComputedNode>(entity);
                let at = app.world().get::<UiGlobalTransform>(entity);
                at.unwrap().translation - node.unwrap().size() / 2.0
            };
            assert_eq!(
                corner(fade),
                corner(area),
                "stays as it scrolls"
            );
        }
    }

    #[test]
    fn the_fade_stops_short_of_the_gutters_a_bar_keeps() {
        let mut app = laid_out_at(1.0);
        let (_, area, fade) = page(&mut app);
        app.world_mut().resource_mut::<ScrollbarStyle>().floating =
            false;
        run_frames(&mut app, 4);
        let gutter = app
            .world()
            .get::<ComputedNode>(area)
            .unwrap()
            .scrollbar_size;
        assert!(gutter.x > 0.0 && gutter.y > 0.0);
        assert_near(
            size(&app, fade),
            [200.0 - gutter.x, 100.0 - gutter.y],
        );
    }

    #[test]
    fn an_end_fades_toward_the_side_that_has_more_to_scroll() {
        let mut app = laid_out_at(1.0);
        let (_, area, fade) = page(&mut app);
        scroll_to(&mut app, area, 100.0, 100.0);
        let layers = layers(&app, fade);
        let angles = layers
            .iter()
            .map(|(angle, _)| *angle)
            .collect::<Vec<_>>();
        assert_eq!(
            angles,
            [
                LinearGradient::TO_BOTTOM,
                LinearGradient::TO_TOP,
                LinearGradient::TO_RIGHT,
                LinearGradient::TO_LEFT,
            ]
        );
        for (_, colour) in layers {
            assert!(
                (colour.alpha() - 1.0).abs() < 0.01,
                "a whole reach in, fully shown"
            );
            let back = Srgba::from(BACK);
            let got = Srgba::from(colour);
            assert!((got.red - back.red).abs() < 0.01);
        }
    }

    #[test]
    fn an_end_with_nothing_past_it_shows_no_fade() {
        let mut app = laid_out_at(1.0);
        let (_, area, fade) = page(&mut app);
        assert_eq!(
            angles(&app, fade),
            [LinearGradient::TO_TOP, LinearGradient::TO_LEFT]
        );

        // 400 tall in 100 and 500 wide in 200, in a margin of 10.
        scroll_to(&mut app, area, 1000.0, 1000.0);
        assert_eq!(
            angles(&app, fade),
            [LinearGradient::TO_BOTTOM, LinearGradient::TO_RIGHT]
        );
    }

    #[test]
    fn a_fade_grows_with_what_is_past_the_end() {
        let mut app = laid_out_at(1.0);
        let (_, area, fade) = page(&mut app);
        scroll_to(&mut app, area, 0.0, 7.0);
        let (_, top) = layers(&app, fade)[0];
        assert!((top.alpha() - 7.0 / 28.0).abs() < 0.02);
    }

    #[test]
    fn the_reach_of_a_fade_is_a_parameter() {
        let mut app = laid_out_at(1.0);
        let (_, area, fade) = page_of(
            &mut app,
            scroll((frame()
                .width(px(500.0))
                .height(px(400.0))
                .shrink(0.0),))
            .edge_fade(14.0)
            .width(px(200.0))
            .height(px(100.0)),
        );
        scroll_to(&mut app, area, 0.0, 7.0);
        let (_, top) = layers(&app, fade)[0];
        assert!((top.alpha() - 7.0 / 14.0).abs() < 0.02);
    }

    #[test]
    fn an_axis_that_does_not_scroll_shows_no_fade() {
        let mut app = laid_out_at(1.0);
        let (_, _, fade) = page_of(
            &mut app,
            scroll((frame()
                .width(px(500.0))
                .height(px(400.0))
                .shrink(0.0),))
            .overflow(Overflow::scroll_y())
            .width(px(200.0))
            .height(px(100.0))
            .gap(0.0),
        );
        assert_eq!(angles(&app, fade), [LinearGradient::TO_TOP]);
    }

    #[test]
    fn the_edge_fade_follows_the_area_s_marker() {
        let mut app = laid_out_at(1.0);
        let (_, area, fade) = page_of(
            &mut app,
            scroll((frame()
                .width(px(500.0))
                .height(px(400.0))
                .shrink(0.0),))
            .no_edge_fade()
            .width(px(200.0))
            .height(px(100.0)),
        );
        assert!(layers(&app, fade).is_empty());

        app.world_mut().entity_mut(area).remove::<NoEdgeFade>();
        run_frames(&mut app, 2);
        assert!(!layers(&app, fade).is_empty());

        app.world_mut().entity_mut(area).insert(NoEdgeFade);
        run_frames(&mut app, 2);
        assert!(layers(&app, fade).is_empty());
    }

    #[derive(Resource)]
    struct Ids(Vec<u32>);

    /// The children of `area` that are rows.
    fn rows(app: &App, area: Entity) -> Vec<Entity> {
        children(app, area)
            .into_iter()
            .filter(|&node| app.world().get::<Text>(node).is_some())
            .collect()
    }

    #[test]
    fn an_each_in_a_scroll_area_keeps_its_rows_beside_the_fade() {
        let mut app = laid_out_at(1.0);
        app.insert_resource(Ids(vec![1, 2, 3]));
        let area = mount::<Plain>(
            app.world_mut(),
            each(
                resource::<Ids, _>(|ids| ids.0.clone()),
                |id| *id,
                |id| label(id.to_string()).boxed(),
            )
            .within(scroll(())),
        );
        run_frames(&mut app, 2);
        let [one, two, three] = rows(&app, area)[..] else {
            panic!("three rows");
        };

        app.world_mut().resource_mut::<Ids>().0 = vec![3, 4, 1];
        run_frames(&mut app, 2);
        let [now_three, four, now_one] = rows(&app, area)[..] else {
            panic!("three rows");
        };
        assert_eq!((now_one, now_three), (one, three));
        assert_ne!(four, two);
        let mut fades = app.world_mut().query::<(&Fade, &ChildOf)>();
        let [(_, parent)] =
            fades.iter(app.world()).collect::<Vec<_>>()[..]
        else {
            panic!("one fade");
        };
        assert_eq!(parent.parent(), area);

        let shown = rows(&app, area);
        let index = |node: Entity| {
            app.world().get::<ComputedStackIndex>(node).unwrap().0
        };
        let fade = children(&app, area)
            .into_iter()
            .find(|&node| app.world().get::<Fade>(node).is_some())
            .unwrap();
        let rest = children(&app, area)
            .into_iter()
            .filter(|&node| node != fade && !shown.contains(&node))
            .collect::<Vec<_>>();
        assert!(!rest.is_empty(), "the bars are children");
        for row in &shown {
            assert!(
                index(*row) < index(fade),
                "the fade is over a row"
            );
        }
        for bar in rest {
            assert!(
                index(fade) < index(bar),
                "a bar is over the fade"
            );
        }
    }

    #[test]
    fn an_area_that_fits_shows_no_fade_at_all() {
        let mut app = laid_out_at(1.0);
        let (_, _, fade) = page_of(
            &mut app,
            scroll((frame()
                .width(px(100.0))
                .height(px(50.0))
                .shrink(0.0),))
            .width(px(200.0))
            .height(px(100.0))
            .gap(0.0),
        );
        assert!(layers(&app, fade).is_empty());
    }

    #[test]
    fn a_reach_that_is_not_positive_shows_no_fade() {
        for reach in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            let mut app = laid_out_at(1.0);
            let (_, area, fade) = page_of(
                &mut app,
                scroll((frame()
                    .width(px(500.0))
                    .height(px(400.0))
                    .shrink(0.0),))
                .edge_fade(reach)
                .width(px(200.0))
                .height(px(100.0)),
            );
            scroll_to(&mut app, area, 0.0, 7.0);
            assert!(layers(&app, fade).is_empty(), "{reach}");
        }
    }

    #[test]
    fn a_gradient_only_ground_is_read_where_the_end_sits() {
        let mut app = laid_out_at(1.0);
        let (root, area, fade) = page(&mut app);
        app.world_mut()
            .entity_mut(root)
            .insert((BackgroundColor(Color::NONE), grey()));
        scroll_to(&mut app, area, 0.0, 100.0);
        let layers = layers(&app, fade);
        let red = |angle| {
            let (_, colour) =
                layers.iter().find(|(at, _)| *at == angle).unwrap();
            Srgba::from(*colour).red
        };
        let (top, bottom) = (
            red(LinearGradient::TO_BOTTOM),
            red(LinearGradient::TO_TOP),
        );
        assert!(top < bottom, "darker higher up");
        assert!(bottom < 0.99 && top > 0.0);
    }

    #[test]
    fn a_translucent_ground_shows_no_fade() {
        let mut app = laid_out_at(1.0);
        let (root, area, fade) = page(&mut app);
        app.world_mut()
            .entity_mut(root)
            .insert(BackgroundColor(BACK.with_alpha(0.5)));
        scroll_to(&mut app, area, 100.0, 100.0);
        assert!(layers(&app, fade).is_empty());
    }
}
