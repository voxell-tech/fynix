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
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::query::{With, Without};
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::Query;
use bevy::math::Vec2;
use bevy::picking::Pickable;
use bevy::ui::{
    BackgroundColor, BackgroundGradient, ColorStop, ComputedNode,
    Gradient, InterpolationColorSpace, LinearGradient, Node,
    OverflowAxis, PositionType, UiGlobalTransform, UiSystems, Val,
    percent, px,
};

use super::ScrollGoal;
use crate::tokens::SpacingTokens;
use crate::views::{BehaviorExt, FrameProps, column, frame};
use crate::{Bevy, View};

/// How far in from an end of a scroll area's viewport its fade
/// reaches, in logical pixels, at most half the viewport.
const REACH: f32 = 28.0;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, shade.after(UiSystems::Layout));
}

/// An end of the viewport of the scroll area beside it, faded while
/// there is more past it. Its node is placed over the viewport each
/// frame, after layout, so it follows the area's own box.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
#[require(BackgroundGradient, Pickable = Pickable::IGNORE)]
enum End {
    Top,
    Bottom,
    Left,
    Right,
}

impl End {
    fn is_horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// `area`, a [`scroll`](crate::views::scroll) area, with the ends of
/// its viewport fading where there is more to scroll, up and down
/// and side to side. It takes the height left, as the area did. A
/// bar's gutter is left out of the viewport, so a fade never covers
/// a thumb. Only the axes the area scrolls are faded.
///
/// An end fades into the colour of the nearest ancestor that paints
/// one. See the module docs for what is read; with any other
/// paint the end shows no fade. The fade takes effect a frame after
/// the area's layout changes.
pub fn faded<T>(area: impl View<Bevy, T>) -> impl View<Bevy, T>
where
    T: SpacingTokens + Send + Sync + 'static,
{
    column((
        area,
        end(End::Top),
        end(End::Bottom),
        end(End::Left),
        end(End::Right),
    ))
    .gap(0.0)
    .grow(1.0)
    .min_height(px(0.0))
}

fn end<T>(end: End) -> impl View<Bevy, T>
where
    T: SpacingTokens + Send + Sync + 'static,
{
    frame().position(PositionType::Absolute).tagged(end)
}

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
    Without<End>,
>;

/// Where a box sits and what room it leaves, in physical pixels.
struct Placed {
    /// The top left of the box's padding box.
    origin: Vec2,
    /// The room inside its border.
    inner: Vec2,
}

fn placed(node: &ComputedNode, at: &UiGlobalTransform) -> Placed {
    let size = node.size();
    let border = node.border;
    Placed {
        origin: at.translation - size / 2.0
            + Vec2::new(border.min_inset.x, border.min_inset.y),
        inner: size
            - Vec2::new(
                border.min_inset.x + border.max_inset.x,
                border.min_inset.y + border.max_inset.y,
            ),
    }
}

/// The viewport of a scroll area: its padding box less the gutters a
/// bar keeps.
fn viewport(node: &ComputedNode, at: &UiGlobalTransform) -> Placed {
    let mut view = placed(node, at);
    view.inner = (view.inner - node.scrollbar_size).max(Vec2::ZERO);
    view
}

/// Places each end over its area's viewport, and fades it into the
/// colour behind that end, as strongly as there is more to scroll
/// past the end, up to a whole reach.
fn shade(
    mut ends: Query<(
        &End,
        &ChildOf,
        &mut BackgroundGradient,
        &mut Node,
    )>,
    areas: Query<
        (&ComputedNode, &UiGlobalTransform),
        With<ScrollGoal>,
    >,
    styles: Query<&Node, (With<ScrollGoal>, Without<End>)>,
    boxes: Query<(&ComputedNode, &UiGlobalTransform)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    paints: Paints,
) {
    for (end, parent, mut gradient, mut node) in &mut ends {
        let parent = parent.parent();
        let area =
            children.get(parent).into_iter().flatten().find_map(
                |&child| {
                    Some((
                        areas.get(child).ok()?,
                        styles.get(child).ok()?,
                    ))
                },
            );
        let (Some(((area, at), ui)), Ok((wrapper, wrapper_at))) =
            (area, boxes.get(parent))
        else {
            gradient.set_if_neq(BackgroundGradient::default());
            continue;
        };
        let scale = area.inverse_scale_factor();
        let view = viewport(area, at);
        let wrapper = placed(wrapper, wrapper_at);
        let (across, along) = if end.is_horizontal() {
            (view.inner.x, view.inner.y)
        } else {
            (view.inner.y, view.inner.x)
        };
        let whole = REACH / scale;
        let reach = whole.min(along / 2.0);
        let offset = view.origin - wrapper.origin;
        let (from, size) = match end {
            End::Top => (offset, Vec2::new(across, reach)),
            End::Bottom => (
                offset + Vec2::new(0.0, view.inner.y - reach),
                Vec2::new(across, reach),
            ),
            End::Left => (offset, Vec2::new(reach, across)),
            End::Right => (
                offset + Vec2::new(view.inner.x - reach, 0.0),
                Vec2::new(reach, across),
            ),
        };
        let place = (
            px(from.x * scale),
            px(from.y * scale),
            px(size.x * scale),
            px(size.y * scale),
        );
        if (node.left, node.top, node.width, node.height) != place {
            (node.left, node.top, node.width, node.height) = place;
            node.right = Val::Auto;
            node.bottom = Val::Auto;
        }

        let edge = match end {
            End::Top => view.origin.y,
            End::Bottom => view.origin.y + view.inner.y,
            End::Left | End::Right => {
                view.origin.y + view.inner.y / 2.0
            }
        };
        let Some(ground) = ground(parent, edge, &parents, &paints)
        else {
            gradient.set_if_neq(BackgroundGradient::default());
            continue;
        };
        let (axis, scrolled, content) = if end.is_horizontal() {
            (
                ui.overflow.y,
                area.scroll_position.y,
                area.content_size().y,
            )
        } else {
            (
                ui.overflow.x,
                area.scroll_position.x,
                area.content_size().x,
            )
        };
        // An axis that does not scroll has nothing past its ends.
        if axis != OverflowAxis::Scroll {
            gradient.set_if_neq(BackgroundGradient::default());
            continue;
        }
        let past = match end {
            End::Top | End::Left => scrolled,
            End::Bottom | End::Right => content - along - scrolled,
        };
        let shown = (past / whole).clamp(0.0, 1.0);
        gradient.set_if_neq(fade(*end, ground, shown));
    }
}

/// The colour at physical height `y` of the nearest of `from` and
/// its ancestors to paint one, or `None` when that paint is
/// translucent or cannot be read.
fn ground(
    from: Entity,
    y: f32,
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
            let along =
                (y - (at.translation.y - height / 2.0)) / height;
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

/// A gradient from `ground` at `shown` opacity at the end to clear.
fn fade(end: End, ground: Color, shown: f32) -> BackgroundGradient {
    if shown <= 0.0 {
        return BackgroundGradient::default();
    }
    let stops = vec![
        ColorStop::new(ground.with_alpha(shown), percent(0.0)),
        ColorStop::new(ground.with_alpha(0.0), percent(100.0)),
    ];
    BackgroundGradient::from(match end {
        End::Top => LinearGradient::to_bottom(stops),
        End::Bottom => LinearGradient::to_top(stops),
        End::Left => LinearGradient::to_right(stops),
        End::Right => LinearGradient::to_left(stops),
    })
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::entity::Entity;
    use bevy::ui::{Overflow, ScrollPosition, UiRect};

    use super::*;
    use crate::mount;
    use crate::scroll::{ScrollbarStyle, ScrollbarVisibility};
    use crate::tests::layout::{laid_out_at, run_frames};
    use crate::tests::{Plain, children};
    use crate::views::scroll;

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

    /// A 600 by 300 page filled with `BACK`, holding a 200 by 100
    /// area with a 10 margin and 500 by 400 to scroll. Returns the
    /// page, the area, and the ends: top, bottom, left, right.
    fn page(app: &mut App) -> (Entity, Entity, [Entity; 4]) {
        let root = mount::<Plain>(
            app.world_mut(),
            column((faded(
                scroll((frame()
                    .width(px(500.0))
                    .height(px(400.0))
                    .shrink(0.0),))
                .width(px(200.0))
                .height(px(100.0))
                .margin(UiRect::all(px(10.0)))
                .gap(0.0),
            ),))
            .fill(BACK)
            .width(px(600.0))
            .height(px(300.0)),
        );
        app.world_mut().resource_mut::<ScrollbarStyle>().visibility =
            ScrollbarVisibility::WhenNeeded;
        let wrapper = children(app, root)[0];
        let kids = children(app, wrapper);
        run_frames(app, 4);
        (root, kids[0], [kids[1], kids[2], kids[3], kids[4]])
    }

    /// Where an end sits in logical pixels as left, top, width and
    /// height, and the first stop of its fade.
    fn read(
        app: &App,
        end: Entity,
    ) -> ([f32; 4], Option<(f32, Color)>) {
        let node = app.world().get::<Node>(end).unwrap();
        let logical = |val: Val| match val {
            Val::Px(length) => length,
            other => panic!("not placed: {other:?}"),
        };
        let place = [
            logical(node.left),
            logical(node.top),
            logical(node.width),
            logical(node.height),
        ];
        let fade = app
            .world()
            .get::<BackgroundGradient>(end)
            .unwrap()
            .0
            .first()
            .map(|gradient| {
                let Gradient::Linear(line) = gradient else {
                    panic!("not linear")
                };
                (line.angle, line.stops[0].color)
            });
        (place, fade)
    }

    fn scroll_to(app: &mut App, area: Entity, x: f32, y: f32) {
        let mut at = app.world_mut().get_mut::<ScrollPosition>(area);
        let at = at.as_mut().unwrap();
        at.x = x;
        at.y = y;
        run_frames(app, 4);
    }

    fn assert_near(got: [f32; 4], want: [f32; 4]) {
        assert!(
            got.iter()
                .zip(want)
                .all(|(got, want)| (got - want).abs() < 0.01),
            "{got:?} is not {want:?}"
        );
    }

    #[test]
    fn the_ends_follow_a_margined_area_that_does_not_fill_its_page() {
        for scale in [1.0, 1.5, 2.0] {
            let mut app = laid_out_at(scale);
            let (_, _, [top, bottom, left, right]) = page(&mut app);
            assert_near(read(&app, top).0, [10.0, 10.0, 200.0, 28.0]);
            assert_near(
                read(&app, bottom).0,
                [10.0, 82.0, 200.0, 28.0],
            );
            assert_near(
                read(&app, left).0,
                [10.0, 10.0, 28.0, 100.0],
            );
            assert_near(
                read(&app, right).0,
                [182.0, 10.0, 28.0, 100.0],
            );
        }
    }

    #[test]
    fn the_ends_stop_short_of_the_gutters_a_bar_keeps() {
        let mut app = laid_out_at(1.0);
        let (_, area, [top, bottom, left, right]) = page(&mut app);
        app.world_mut().resource_mut::<ScrollbarStyle>().floating =
            false;
        run_frames(&mut app, 4);
        let gutter = app
            .world()
            .get::<ComputedNode>(area)
            .unwrap()
            .scrollbar_size;
        assert!(gutter.x > 0.0 && gutter.y > 0.0);
        let (gx, gy) = (gutter.x, gutter.y);
        assert_near(
            read(&app, top).0,
            [10.0, 10.0, 200.0 - gx, 28.0],
        );
        assert_near(
            read(&app, bottom).0,
            [10.0, 10.0 + 100.0 - gy - 28.0, 200.0 - gx, 28.0],
        );
        assert_near(
            read(&app, left).0,
            [10.0, 10.0, 28.0, 100.0 - gy],
        );
        assert_near(
            read(&app, right).0,
            [10.0 + 200.0 - gx - 28.0, 10.0, 28.0, 100.0 - gy],
        );
    }

    #[test]
    fn an_end_fades_toward_the_side_that_has_more_to_scroll() {
        let mut app = laid_out_at(1.0);
        let (_, area, ends) = page(&mut app);
        scroll_to(&mut app, area, 100.0, 100.0);
        let [top, bottom, left, right] = ends;
        let [t, b, l, r] = [top, bottom, left, right]
            .map(|end| read(&app, end).1.expect("a fade"));
        assert_eq!(t.0, LinearGradient::TO_BOTTOM);
        assert_eq!(b.0, LinearGradient::TO_TOP);
        assert_eq!(l.0, LinearGradient::TO_RIGHT);
        assert_eq!(r.0, LinearGradient::TO_LEFT);
        for (_, colour) in [t, b, l, r] {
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
        let (_, area, [top, bottom, left, right]) = page(&mut app);
        assert!(read(&app, top).1.is_none());
        assert!(read(&app, left).1.is_none());
        assert!(read(&app, bottom).1.is_some());
        assert!(read(&app, right).1.is_some());

        // 400 tall in 100 and 500 wide in 200, in a margin of 10.
        scroll_to(&mut app, area, 1000.0, 1000.0);
        assert!(read(&app, top).1.is_some());
        assert!(read(&app, left).1.is_some());
        assert!(read(&app, bottom).1.is_none());
        assert!(read(&app, right).1.is_none());
    }

    #[test]
    fn a_fade_grows_with_what_is_past_the_end() {
        let mut app = laid_out_at(1.0);
        let (_, area, [top, ..]) = page(&mut app);
        scroll_to(&mut app, area, 0.0, 7.0);
        let (_, fade) = read(&app, top);
        let alpha = fade.unwrap().1.alpha();
        assert!((alpha - 7.0 / 28.0).abs() < 0.02, "{alpha}");
    }

    #[test]
    fn an_axis_that_does_not_scroll_shows_no_fade() {
        let mut app = laid_out_at(1.0);
        mount::<Plain>(
            app.world_mut(),
            column((faded(
                scroll((frame()
                    .width(px(500.0))
                    .height(px(400.0))
                    .shrink(0.0),))
                .overflow(Overflow::scroll_y())
                .width(px(200.0))
                .height(px(100.0))
                .gap(0.0),
            ),))
            .fill(BACK)
            .width(px(600.0))
            .height(px(300.0)),
        );
        run_frames(&mut app, 4);
        let mut fades =
            app.world_mut().query::<(&End, &BackgroundGradient)>();
        for (end, fade) in fades.iter(app.world()) {
            let shown = !fade.0.is_empty();
            assert_eq!(shown, *end == End::Bottom);
        }
    }

    #[test]
    fn an_area_that_fits_shows_no_fade_at_all() {
        let mut app = laid_out_at(1.0);
        mount::<Plain>(
            app.world_mut(),
            column((faded(
                scroll((frame()
                    .width(px(100.0))
                    .height(px(50.0))
                    .shrink(0.0),))
                .width(px(200.0))
                .height(px(100.0))
                .gap(0.0),
            ),))
            .fill(BACK)
            .width(px(600.0))
            .height(px(300.0)),
        );
        run_frames(&mut app, 4);
        let mut fades =
            app.world_mut().query::<(&End, &BackgroundGradient)>();
        assert_eq!(fades.iter(app.world()).count(), 4);
        assert!(
            fades
                .iter(app.world())
                .all(|(_, fade)| fade.0.is_empty())
        );
    }

    #[test]
    fn a_gradient_only_ground_is_read_where_the_end_sits() {
        let mut app = laid_out_at(1.0);
        let (root, area, [top, bottom, ..]) = page(&mut app);
        app.world_mut()
            .entity_mut(root)
            .insert((BackgroundColor(Color::NONE), grey()));
        scroll_to(&mut app, area, 0.0, 100.0);
        let red = |end| Srgba::from(read(&app, end).1.unwrap().1).red;
        assert!(red(top) < red(bottom), "darker higher up");
        assert!(red(bottom) < 0.99 && red(top) > 0.0);
    }

    #[test]
    fn a_translucent_ground_shows_no_fade() {
        let mut app = laid_out_at(1.0);
        let (root, area, ends) = page(&mut app);
        app.world_mut()
            .entity_mut(root)
            .insert(BackgroundColor(BACK.with_alpha(0.5)));
        scroll_to(&mut app, area, 100.0, 100.0);
        for end in ends {
            assert!(read(&app, end).1.is_none());
        }
    }
}
