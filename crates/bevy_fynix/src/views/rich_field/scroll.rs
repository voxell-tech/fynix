//! A rich field with more lines than are visible: the height it
//! stops growing at, and the scrolling that keeps the caret in view.
//!
//! The view is `lines` lines of its text high, whatever lines are
//! visible, and scrolls by the pixel to keep the caret's line fully
//! in view. A line with an atom taller than the text is taller, and
//! is clipped at an edge while the caret is elsewhere.

use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::Component;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::system::Query;
use bevy::math::Vec2;
use bevy::text::{FontSize, TextFont};
use bevy::ui::{
    ComputedNode, IgnoreScroll, Node, ScrollPosition,
    UiGlobalTransform, Val, px,
};
use parley::{Brush, Layout};

use super::RichField;
use crate::scroll::ScrollGoal;
use crate::views::overlay::{
    DrawnLayout, line_tops, shift_descendants,
};
use crate::views::rich::rounded_line_height;

/// On a field's root: how many lines its text shows before it
/// scrolls.
#[derive(Component)]
pub(super) struct MaxLines(pub usize);

/// What the view last scrolled to show the caret for: the line it
/// was on, how many lines there were, and how high the view was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CaretReveal {
    line: usize,
    count: usize,
    view: f32,
}

/// The space each line of `layout` occupies, one under the other, as
/// where it starts and ends in the layout's pixels.
fn line_extents<B: Brush>(layout: &Layout<B>) -> Vec<(f32, f32)> {
    line_tops(layout)
        .into_iter()
        .zip(layout.lines())
        .map(|(top, line)| (top, top + line.metrics().line_height))
        .collect()
}

/// The line the point `y` of the layout is in.
fn line_at(line_extents: &[(f32, f32)], y: f32) -> usize {
    line_extents
        .iter()
        .position(|(top, bottom)| *top <= y && y < *bottom)
        .unwrap_or(line_extents.len().saturating_sub(1))
}

/// How high the view of `lines` lines of a text in `font` is, in
/// logical pixels.
fn view_height(font: &TextFont, lines: usize) -> f32 {
    let size = match font.font_size {
        FontSize::Px(size) => size,
        _ => 0.0,
    };
    lines as f32 * rounded_line_height(size)
}

/// Where a view `view` high, scrolled to `at` over `content` that
/// high, scrolls to for the line from `top` to `bottom` to be fully
/// in view: by the least distance, and not past either end.
fn scrolled_to(
    (top, bottom): (f32, f32),
    at: f32,
    view: f32,
    content: f32,
) -> f32 {
    let to = if top < at {
        top
    } else if bottom > at + view {
        bottom - view
    } else {
        at
    };
    to.clamp(0.0, (content - view).max(0.0))
}

/// Whether a field's text is laid out nowhere, as in a tab not shown:
/// its view has no height then, and its scroll position is left as it
/// was for when it is visible again.
fn is_hidden(text: &ComputedNode) -> bool {
    text.size().x <= 0.0 || text.size().y <= 0.0
}

/// Sets the minimum and maximum height of the box of each field's
/// text, before the frame is laid out: a line, and the lines its view
/// shows at most. One with fewer lines is as high as they are, and
/// one with more scrolls from the frame it has them.
///
/// An empty field is fixed at the height of its placeholder, and
/// scrolls over the lines of it that do not fit. Bevy lays an empty
/// text out in a font other than the field's, as high as that font's
/// line, or with no height where the app has no such font. One with a
/// text does not scroll over its placeholder, which nobody sees.
pub(super) fn limit_height(
    fields: Query<(&RichField, Option<&MaxLines>)>,
    texts: Query<(&TextFont, &ChildOf)>,
    placeholders: Query<(&ComputedNode, &ChildOf)>,
    mut nodes: Query<&mut Node>,
) {
    for (field, lines) in &fields {
        let Ok((font, body)) = texts.get(field.text) else {
            continue;
        };
        let Ok((placeholder, holder)) =
            placeholders.get(field.placeholder)
        else {
            continue;
        };
        let is_empty = field.shows_placeholder();
        let line = view_height(font, 1);
        let most = lines.map(|lines| view_height(font, lines.0));
        let (min_height, max_height) = if is_empty {
            let height = placeholder.size().y
                * placeholder.inverse_scale_factor();
            let height =
                px(height.min(most.unwrap_or(f32::MAX)).max(line));
            (height, height)
        } else {
            (px(line), most.map_or(Val::Auto, px))
        };
        let bottom = if is_empty { Val::Auto } else { px(0.0) };
        if let Ok(mut node) = nodes.get_mut(holder.parent())
            && node.bottom != bottom
        {
            node.bottom = bottom;
        }
        let Ok(mut node) = nodes.get_mut(body.parent()) else {
            continue;
        };
        if node.min_height != min_height {
            node.min_height = min_height;
        }
        if node.max_height != max_height {
            node.max_height = max_height;
        }
    }
}

/// Scrolls each field whose caret or view changed so the caret's
/// line is fully in view.
pub(super) fn reveal(
    mut fields: Query<(&mut RichField, &MaxLines)>,
    texts: Query<(&DrawnLayout, &ComputedNode, &TextFont, &ChildOf)>,
    mut bodies: Query<(
        &ComputedNode,
        &mut ScrollPosition,
        &mut ScrollGoal,
        &Children,
    )>,
    mut drawn: Query<(
        &mut UiGlobalTransform,
        Option<&Children>,
        Option<&IgnoreScroll>,
    )>,
) {
    for (mut field, MaxLines(lines)) in &mut fields {
        let field = field.bypass_change_detection();
        let Ok((block, text, font, body)) = texts.get(field.text)
        else {
            continue;
        };
        let layout = &block.0;
        if field.is_stale(layout) || is_hidden(text) {
            continue;
        }
        let Ok((area, mut position, mut goal, children)) =
            bodies.get_mut(body.parent())
        else {
            continue;
        };
        let scale = text.inverse_scale_factor();
        let line_extents = line_extents(layout);
        let caret =
            field.selection(layout).focus().geometry(layout, 1.0);
        let line = line_at(
            &line_extents,
            ((caret.y0 + caret.y1) / 2.0) as f32,
        );
        let view = view_height(font, *lines) / scale;
        let seen = CaretReveal {
            line,
            count: line_extents.len(),
            view,
        };
        if field.last_revealed == Some(seen) {
            continue;
        }
        field.last_revealed = Some(seen);
        let Some(&line_extent) = line_extents.get(line) else {
            continue;
        };
        let content =
            line_extents.last().map_or(0.0, |(_, end)| *end);
        let to = scrolled_to(
            line_extent,
            position.y / scale,
            view,
            content,
        ) * scale;
        let by = to - position.y;
        if by != 0.0 {
            // An ease in progress would continue toward its previous
            // target.
            *goal = ScrollGoal::default();
            goal.scroll_by(
                &mut position,
                Vec2::Y * by,
                Vec2::Y * to,
                false,
            );
            // This frame's layout has run, so the rendered children
            // are shifted now as the next layout will scroll them,
            // clamped and floored as it is, or the new lines would be
            // visible a frame late.
            let physical = scale.recip();
            let max_scroll =
                (area.content_size.y - area.size.y).max(0.0);
            let next = (position.y * physical)
                .clamp(0.0, max_scroll)
                .floor();
            let moved = next - area.scroll_position.y;
            if moved != 0.0 {
                shift_descendants(
                    children,
                    Vec2::new(0.0, -moved),
                    &mut drawn,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_in_view_leaves_the_view_where_it_is() {
        assert_eq!(
            scrolled_to((20.0, 37.0), 10.0, 68.0, 200.0),
            10.0
        );
    }

    #[test]
    fn a_line_out_of_view_is_brought_to_the_nearest_edge() {
        assert_eq!(scrolled_to((0.0, 17.0), 10.0, 68.0, 200.0), 0.0);
        assert_eq!(
            scrolled_to((100.0, 120.0), 10.0, 68.0, 200.0),
            52.0
        );
    }

    #[test]
    fn a_view_never_scrolls_past_its_text() {
        assert_eq!(
            scrolled_to((190.0, 210.0), 0.0, 68.0, 200.0),
            132.0
        );
        assert_eq!(scrolled_to((0.0, 17.0), 0.0, 68.0, 40.0), 0.0);
    }
}
