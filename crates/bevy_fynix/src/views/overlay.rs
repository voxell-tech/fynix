//! Nodes positioned over a text where its layout places them, such as
//! a caret or an atom's view.
//!
//! Bevy lays a text out after the rest of the UI, so a node
//! positioned by its layout is moved after the frame's layout has
//! run, and would be drawn where it was until the next frame. The
//! `UiGlobalTransform` the frame renders it with is moved too.

use bevy::camera::visibility::{InheritedVisibility, Visibility};
use bevy::ecs::change_detection::{
    DetectChanges, DetectChangesMut, Mut, Ref,
};
use bevy::ecs::component::Component;
use bevy::ecs::hierarchy::Children;
use bevy::ecs::query::QueryFilter;
use bevy::ecs::system::Query;
use bevy::math::{Rect, Vec2};
use bevy::text::{
    ComputedTextBlock, LineBreak, TextBrush, TextLayout,
};
use bevy::ui::{
    ComputedNode, IgnoreScroll, Node, UiGlobalTransform, Val, px,
};
use parley::{AlignmentOptions, Brush, Layout};

/// On a text that has nodes positioned over it: its layout, its lines
/// broken as Bevy rendered them.
///
/// Bevy breaks the lines of the layout it stores at other widths as
/// it measures the text, and breaks them at the node's width again
/// only when the text or the node changes. What it stores can then be
/// broken differently from what it rendered, and nodes positioned
/// over it would be off by whole lines.
#[derive(Component, Default)]
pub(crate) struct DrawnLayout(pub Layout<TextBrush>);

/// Breaks the lines of each [`DrawnLayout`] as Bevy rendered them,
/// once Bevy has laid its text out.
pub(crate) fn sync_drawn_layout(
    mut texts: Query<(
        Ref<ComputedTextBlock>,
        Ref<ComputedNode>,
        &TextLayout,
        &mut DrawnLayout,
    )>,
) {
    for (block, node, text, mut drawn) in &mut texts {
        if !block.is_changed()
            && !node.is_changed()
            && !drawn.is_added()
        {
            continue;
        }
        let mut layout = block.buffer().clone();
        let width = match text.linebreak {
            LineBreak::NoWrap => None,
            _ => Some(node.content_box().size().x),
        };
        layout.break_all_lines(width);
        layout
            .align(text.justify.into(), AlignmentOptions::default());
        drawn.0 = layout;
    }
}

/// Where each line of `layout` starts, in its pixels: the top of the
/// space the line occupies, which the line after starts below. Its
/// glyphs and boxes can extend past it, so this is not its box.
pub(crate) fn line_tops<B: Brush>(layout: &Layout<B>) -> Vec<f32> {
    let mut tops = Vec::with_capacity(layout.len());
    let mut y = 0.0_f64;
    for line in layout.lines() {
        // As the layout positions its lines, at whole pixels.
        tops.push(y.round() as f32);
        y += f64::from(line.metrics().line_height);
    }
    tops
}

/// Positions `node` over `rect`, in logical pixels from where its
/// position starts. It has no children. Nothing is marked changed
/// when it is positioned there already.
pub(crate) fn set_rect(
    node: &mut Mut<Node>,
    computed: &mut Mut<ComputedNode>,
    transform: &mut Mut<UiGlobalTransform>,
    rect: Rect,
) {
    let (left, top) = (px(rect.min.x), px(rect.min.y));
    let (width, height) = (px(rect.width()), px(rect.height()));
    if node.left == left
        && node.top == top
        && node.width == width
        && node.height == height
    {
        return;
    }
    if let (Val::Px(x), Val::Px(y)) = (node.left, node.top) {
        let scale = computed.inverse_scale_factor.recip();
        let size = rect.size() * scale;
        // The center moves with the corner, and by half the growth.
        let by = (rect.min - Vec2::new(x, y)) * scale
            + (size - computed.size) / 2.0;
        shift(transform, by);
        computed.size = size;
        computed.unrounded_size = size;
    }
    node.left = left;
    node.top = top;
    node.width = width;
    node.height = height;
}

/// Positions the corner of `node` at `at`, in logical pixels from
/// where its position starts, keeping its size. Returns how far its
/// rendered position moved, in physical pixels of the window, for its
/// descendants to move as far, or `None` when it did not move, which
/// marks nothing changed.
pub(crate) fn set_position(
    node: &mut Mut<Node>,
    computed: &ComputedNode,
    transform: &mut Mut<UiGlobalTransform>,
    at: Vec2,
) -> Option<Vec2> {
    let (left, top) = (px(at.x), px(at.y));
    if node.left == left && node.top == top {
        return None;
    }
    let moved = match (node.left, node.top) {
        (Val::Px(x), Val::Px(y)) => {
            let scale = computed.inverse_scale_factor.recip();
            let before = transform.affine().translation;
            shift(transform, (at - Vec2::new(x, y)) * scale);
            Some(transform.affine().translation - before)
        }
        // Never positioned in pixels before, so it has no position to
        // move from.
        _ => None,
    };
    node.left = left;
    node.top = top;
    moved
}

/// Moves the rendered position of `transform`'s node by `offset`,
/// physical pixels in the node's own space.
fn shift(transform: &mut UiGlobalTransform, offset: Vec2) {
    let mut affine = transform.affine();
    affine.translation += affine.matrix2 * offset;
    *transform = affine.into();
}

/// Moves the rendered position of each node under `children`, and of
/// the nodes under them, by `by`, physical pixels of the window. A
/// child with [`IgnoreScroll`] stays put along the axes it ignores,
/// and so do the nodes under it. Deeper nodes ignore only their own
/// parent's scroll, so their mask does not apply here.
pub(crate) fn shift_descendants<F: QueryFilter>(
    children: &Children,
    by: Vec2,
    under: &mut Query<
        (
            &mut UiGlobalTransform,
            Option<&Children>,
            Option<&IgnoreScroll>,
        ),
        F,
    >,
) {
    let mut stack = children
        .iter()
        .map(|kid| (*kid, by, true))
        .collect::<Vec<_>>();
    while let Some((kid, by, is_child)) = stack.pop() {
        let Ok((mut transform, children, ignore)) =
            under.get_mut(kid)
        else {
            continue;
        };
        let by = match ignore {
            Some(ignore) if is_child => by * Vec2::from(!ignore.0),
            _ => by,
        };
        let mut affine = transform.affine();
        affine.translation += by;
        *transform = affine.into();
        if let Some(children) = children {
            stack
                .extend(children.iter().map(|kid| (*kid, by, false)));
        }
    }
}

/// Shows `node` or hides it, under a parent whose inherited
/// visibility is `parent`. Bevy computes visibility before a text is
/// laid out, so the `InheritedVisibility` this frame renders with is
/// set too.
pub(crate) fn set_visible(
    visibility: &mut Mut<Visibility>,
    inherited: &mut Mut<InheritedVisibility>,
    visible: bool,
    parent: InheritedVisibility,
) {
    visibility.set_if_neq(if visible {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    inherited.set_if_neq(if visible && parent.get() {
        InheritedVisibility::VISIBLE
    } else {
        InheritedVisibility::HIDDEN
    });
}

/// What moving and showing the nodes under a node reads and writes of
/// each.
pub(crate) type DescendantQuery = (
    &'static mut UiGlobalTransform,
    &'static mut InheritedVisibility,
    &'static Visibility,
    Option<&'static Children>,
);

/// Moves the rendered position of each node under `children`, and of
/// the nodes under them, by `by`, physical pixels of the window, and
/// sets their inherited visibility from their parent's,
/// `parent_visible`.
pub(crate) fn sync_descendants<F: QueryFilter>(
    children: &Children,
    by: Vec2,
    parent_visible: bool,
    under: &mut Query<DescendantQuery, F>,
) {
    let mut stack = children
        .iter()
        .map(|kid| (*kid, parent_visible))
        .collect::<Vec<_>>();
    while let Some((kid, parent)) = stack.pop() {
        let Ok((mut transform, mut inherited, visibility, children)) =
            under.get_mut(kid)
        else {
            continue;
        };
        if by != Vec2::ZERO {
            let mut affine = transform.affine();
            affine.translation += by;
            *transform = affine.into();
        }
        let visible = match visibility {
            Visibility::Inherited => parent,
            Visibility::Visible => true,
            Visibility::Hidden => false,
        };
        inherited.set_if_neq(if visible {
            InheritedVisibility::VISIBLE
        } else {
            InheritedVisibility::HIDDEN
        });
        if let Some(children) = children {
            stack.extend(children.iter().map(|kid| (*kid, visible)));
        }
    }
}
