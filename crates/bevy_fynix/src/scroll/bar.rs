//! The bars of a scroll area.
//!
//! A bar has no `Node`: it is positioned after the layout, relative
//! to the area and not the content scrolling in it.

use core::time::Duration;

use bevy::app::{App, PostUpdate};
use bevy::camera::visibility::Visibility;
use bevy::color::{Alpha, Color};
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::Component;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::lifecycle::Add;
use bevy::ecs::observer::On;
use bevy::ecs::query::{With, Without};
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::{Commands, Query, Res};
use bevy::math::{Affine2, Vec2};
use bevy::picking::events::{
    PointerDrag, PointerDragEnd, PointerPress,
};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerLocation;
use bevy::time::Time;
use bevy::ui::{
    BackgroundColor, BorderRadius, ComputedNode,
    ComputedUiRenderTargetInfo, ComputedUiTargetCamera, FocusPolicy,
    Node, OverflowAxis, OverrideClip, ScrollPosition,
    UiGlobalTransform, UiSystems, UiTransform, ZIndex,
    ui_layout_system,
};

use super::{ScrollGoal, overflow};
use crate::backend::Retained;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ScrollbarStyle>()
        .add_observer(add_thumbs)
        .add_observer(on_thumb_press)
        .add_observer(on_thumb_drag)
        .add_observer(on_thumb_drag_end)
        .add_systems(
            PostUpdate,
            (
                reserve_scrollbar_space.in_set(UiSystems::Prepare),
                place_thumbs
                    .in_set(UiSystems::Layout)
                    .after(ui_layout_system),
            ),
        );
}

/// When a scroll area shows its bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarVisibility {
    /// Never. The wheel still scrolls.
    Hidden,
    /// While the area scrolls or the pointer is near the edge the bar
    /// runs along, fading out after a delay.
    #[default]
    WhenActive,
    /// While there is something to scroll that way.
    WhenNeeded,
    Always,
}

/// On a scroll area: the style of its own bars, in place of the
/// [`ScrollbarStyle`] every other area shares.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct OwnScrollbar(pub ScrollbarStyle);

/// How the bars of scroll areas look and where they are placed.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarStyle {
    pub visibility: ScrollbarVisibility,
    /// Drawn over the content, occupying no space. Otherwise the
    /// area reserves space for a bar along each edge it scrolls by,
    /// needed or not, so the content does not shift when one
    /// appears.
    pub floating: bool,
    /// A bar's thickness.
    pub width: f32,
    /// The gap around a bar: to the edge of the area, and at each
    /// end of its track.
    pub inset: f32,
    /// The shortest a bar gets, however much there is to scroll.
    pub min_length: f32,
    pub rest: Color,
    /// A bar under the pointer, or dragged.
    pub highlight: Color,
    /// How near its edge the pointer has to be to show a bar again,
    /// for [`ScrollbarVisibility::WhenActive`].
    pub reveal_distance: f32,
    /// How long such a bar stays visible once it is idle.
    pub hide_delay: Duration,
    /// How long a bar takes to fade in or out.
    pub fade: Duration,
}

impl Default for ScrollbarStyle {
    fn default() -> Self {
        Self {
            visibility: ScrollbarVisibility::WhenActive,
            floating: true,
            width: 6.0,
            inset: 2.0,
            min_length: 24.0,
            rest: Color::WHITE.with_alpha(0.16),
            highlight: Color::WHITE.with_alpha(0.4),
            reveal_distance: 16.0,
            hide_delay: Duration::from_millis(800),
            fade: Duration::from_millis(150),
        }
    }
}

impl ScrollbarStyle {
    /// The style of an area: its `own` when it has one.
    fn or<'a>(&'a self, own: Option<&'a OwnScrollbar>) -> &'a Self {
        own.map_or(self, |own| &own.0)
    }

    /// The space an area reserves along an edge for a bar.
    fn reserved_space(&self) -> f32 {
        let shown = self.visibility != ScrollbarVisibility::Hidden;
        if shown && !self.floating {
            self.width + 2.0 * self.inset
        } else {
            0.0
        }
    }
}

/// The way a bar scrolls its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    /// `main` along this axis and `cross` across it, as a vector.
    fn vec(self, main: f32, cross: f32) -> Vec2 {
        match self {
            Self::Horizontal => Vec2::new(main, cross),
            Self::Vertical => Vec2::new(cross, main),
        }
    }

    /// The part of `vec` along this way.
    fn of(self, vec: Vec2) -> f32 {
        match self {
            Self::Horizontal => vec.x,
            Self::Vertical => vec.y,
        }
    }
}

/// A bar of the scroll area it is a child of.
#[derive(Component)]
#[require(
    Retained,
    ComputedNode,
    ComputedUiTargetCamera,
    ComputedUiRenderTargetInfo,
    UiTransform,
    BackgroundColor,
    FocusPolicy::Block,
    Visibility,
    ZIndex(2),
    OverrideClip,
    Hovered
)]
struct ScrollThumb {
    axis: Axis,
    dragged: bool,
    /// How far the area was scrolled when the bar was last placed.
    scrolled: f32,
    /// How long the bar has been idle.
    idle: Duration,
    /// How far it has faded in, from 0 to 1.
    opacity: f32,
}

fn add_thumbs(added: On<Add<ScrollGoal>>, mut commands: Commands) {
    for axis in [Axis::Horizontal, Axis::Vertical] {
        commands.spawn((
            ScrollThumb {
                axis,
                dragged: false,
                scrolled: 0.0,
                // It has not been active yet.
                idle: Duration::MAX,
                opacity: 0.0,
            },
            ChildOf(added.entity),
        ));
    }
}

/// Reserves space in each area for the bars that occupy some.
fn reserve_scrollbar_space(
    style: Res<ScrollbarStyle>,
    mut areas: Query<
        (&mut Node, Option<&OwnScrollbar>),
        With<ScrollGoal>,
    >,
) {
    for (mut node, own) in &mut areas {
        let reserved_space = style.or(own).reserved_space();
        if node.scrollbar_width != reserved_space {
            node.scrollbar_width = reserved_space;
        }
    }
}

/// Where a bar is positioned along its area, in the pixels of the
/// area's [`ComputedNode`].
#[derive(Debug, PartialEq)]
struct Bar {
    length: f32,
    /// From the start of the area to the start of the bar.
    offset: f32,
    /// How far the content scrolls as the bar moves a pixel.
    scroll_ratio: f32,
}

impl Bar {
    /// `None` when the area shows no bar this way.
    fn of(
        node: &Node,
        area: &ComputedNode,
        style: &ScrollbarStyle,
        way: Axis,
    ) -> Option<Self> {
        let scrolls = OverflowAxis::Scroll
            == match way {
                Axis::Horizontal => node.overflow.x,
                Axis::Vertical => node.overflow.y,
            };
        // The size available to the content, without the space
        // reserved for the other bar.
        let visible = way.of(area.size() - area.scrollbar_size);
        let range = (way.of(area.content_size()) - visible).max(0.0);
        let shown = match style.visibility {
            ScrollbarVisibility::Hidden => false,
            ScrollbarVisibility::WhenActive
            | ScrollbarVisibility::WhenNeeded => range >= 1.0,
            ScrollbarVisibility::Always => true,
        };
        let scale = area.inverse_scale_factor().recip();
        let inset = style.inset * scale;
        let track = visible - 2.0 * inset;
        if !(scrolls && shown && track > 0.0 && style.width > 0.0) {
            return None;
        }
        let length = (track * visible / (visible + range))
            .max(style.min_length * scale)
            .min(track);
        let thumb_range = track - length;
        let (at, scroll_ratio) = if range > 0.0 && thumb_range > 0.0 {
            let scrolled =
                way.of(area.scroll_position).clamp(0.0, range);
            (scrolled / range * thumb_range, range / thumb_range)
        } else {
            (0.0, 0.0)
        };
        Some(Self {
            length,
            offset: inset + at,
            scroll_ratio,
        })
    }
}

/// What placing a bar reads and writes of it.
type Thumb = (
    &'static mut ScrollThumb,
    &'static ChildOf,
    &'static Hovered,
    &'static ComputedUiRenderTargetInfo,
    &'static mut ComputedNode,
    &'static mut UiGlobalTransform,
    &'static mut BackgroundColor,
    &'static mut Visibility,
);

fn place_thumbs(
    time: Res<Time>,
    style: Res<ScrollbarStyle>,
    pointers: Query<&PointerLocation>,
    areas: Query<(
        &Node,
        &ComputedNode,
        &UiGlobalTransform,
        Option<&OwnScrollbar>,
    )>,
    mut thumbs: Query<Thumb, Without<Node>>,
) {
    for (
        mut thumb,
        parent,
        hovered,
        target,
        mut computed,
        mut transform,
        mut fill,
        mut visibility,
    ) in &mut thumbs
    {
        let placed = areas.get(parent.parent()).ok().and_then(
            |(node, area, at, own)| {
                let style = style.or(own);
                Bar::of(node, area, style, thumb.axis)
                    .map(|bar| (bar, area, at, style))
            },
        );
        let Some((bar, area, at, style)) = placed else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let scale = area.inverse_scale_factor().recip();
        let half = area.size() / 2.0;
        let (half_main, half_cross) = match thumb.axis {
            Axis::Horizontal => (half.x, half.y),
            Axis::Vertical => (half.y, half.x),
        };

        // Kept active by a scroll, a drag, or a pointer near its
        // edge.
        let scrolled = thumb.axis.of(area.scroll_position);
        let pointer_near_edge = || {
            let inverse = at.affine().inverse();
            pointers
                .iter()
                .filter_map(|pointer| pointer.location.as_ref())
                .map(|location| {
                    inverse.transform_point2(
                        location.position * target.scale_factor(),
                    )
                })
                .any(|point| {
                    let (a, b) = match thumb.axis {
                        Axis::Horizontal => (point.x, point.y),
                        Axis::Vertical => (point.y, point.x),
                    };
                    a.abs() <= half_main
                        && b <= half_cross
                        && b >= half_cross
                            - style.reveal_distance * scale
                })
        };
        let active = scrolled != thumb.scrolled
            || thumb.dragged
            || hovered.0
            || pointer_near_edge();
        thumb.scrolled = scrolled;
        thumb.idle = if active {
            Duration::ZERO
        } else {
            thumb.idle.saturating_add(time.delta())
        };
        let showing = style.visibility
            != ScrollbarVisibility::WhenActive
            || thumb.idle < style.hide_delay;
        let step = if style.fade.is_zero() {
            1.0
        } else {
            time.delta_secs() / style.fade.as_secs_f32()
        };
        thumb.opacity = if showing {
            (thumb.opacity + step).min(1.0)
        } else {
            (thumb.opacity - step).max(0.0)
        };
        // Hidden once it has faded out, out of the way of what is
        // under it.
        if thumb.opacity <= 0.0 {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);

        let thick = style.width * scale;
        let size = thumb.axis.vec(bar.length, thick);
        if computed.size != size {
            computed.size = size;
            computed.unrounded_size = size;
            computed.inverse_scale_factor =
                area.inverse_scale_factor();
            computed.border_radius = BorderRadius::MAX.resolve(
                scale,
                size,
                target.physical_size().as_vec2(),
                area.em_size,
                area.rem_size,
            );
        }
        // From the middle of the area to the middle of the bar,
        // which lies along the far edge.
        let middle = thumb.axis.vec(
            -half_main + bar.offset + bar.length / 2.0,
            half_cross - style.inset * scale - thick / 2.0,
        );
        let to = at.affine() * Affine2::from_translation(middle);
        if transform.affine() != to {
            *transform = to.into();
        }

        let color = if thumb.dragged || hovered.0 {
            style.highlight
        } else {
            style.rest
        };
        let color = color.with_alpha(color.alpha() * thumb.opacity);
        if fill.0 != color {
            fill.0 = color;
        }
    }
}

fn on_thumb_press(
    mut press: On<PointerPress>,
    thumbs: Query<(), With<ScrollThumb>>,
) {
    // Or what is under the bar receives the press too.
    if thumbs.contains(press.entity) {
        press.propagate(false);
    }
}

fn on_thumb_drag(
    mut drag: On<PointerDrag>,
    style: Res<ScrollbarStyle>,
    mut thumbs: Query<(&mut ScrollThumb, &ChildOf)>,
    mut areas: Query<(
        &Node,
        &ComputedNode,
        &mut ScrollPosition,
        &mut ScrollGoal,
        Option<&OwnScrollbar>,
    )>,
) {
    let Ok((mut thumb, parent)) = thumbs.get_mut(drag.entity) else {
        return;
    };
    drag.propagate(false);
    thumb.dragged = true;
    let Ok((node, area, mut position, mut goal, own)) =
        areas.get_mut(parent.parent())
    else {
        return;
    };
    let style = style.or(own);
    let Some(bar) = Bar::of(node, area, style, thumb.axis) else {
        return;
    };
    let delta = thumb
        .axis
        .vec(thumb.axis.of(drag.delta) * bar.scroll_ratio, 0.0);
    goal.scroll_by(&mut position, delta, overflow(area), false);
}

fn on_thumb_drag_end(
    end: On<PointerDragEnd>,
    mut thumbs: Query<&mut ScrollThumb>,
) {
    if let Ok(mut thumb) = thumbs.get_mut(end.entity) {
        thumb.dragged = false;
    }
}
