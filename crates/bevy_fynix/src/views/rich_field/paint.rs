//! The caret and the selection of a rich field, drawn as nodes over
//! its text, and where the input method positions its candidates.

use core::ops::Range;
use core::time::Duration;

use bevy::camera::visibility::{InheritedVisibility, Visibility};
use bevy::color::{Alpha, Color};
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::query::{Has, With, Without};
use bevy::ecs::system::{Commands, Local, Query, Res};
use bevy::ecs::world::World;
use bevy::input_focus::InputFocus;
use bevy::math::{Rect, Vec2};
use bevy::picking::Pickable;
use bevy::text::{FontSize, TextFont, TextLayoutInfo};
use bevy::time::{Real, Time};
use bevy::ui::{
    BackgroundColor, ComputedNode, ComputedUiRenderTargetInfo, Node,
    PositionType, UiGlobalTransform, UiScale, ZIndex, px,
};
use bevy::window::{PrimaryWindow, Window};
use parley::editing::{Cursor, Selection};
use parley::layout::Affinity;
use parley::{
    BoundingBox, Brush, Layout, PositionedInlineBox,
    PositionedLayoutItem,
};

use super::{Mark, MarkKind, RichField};
use crate::state::Focused;
use crate::views::atom::AtomBox;
use crate::views::overlay::{DrawnLayout, set_rect, set_visible};
use crate::views::rich::rounded_line_height;

/// The caret is on for this long and off for as long.
const BLINK: Duration = Duration::from_millis(500);

/// How wide the caret is, in the font's size.
const CARET_WIDTH: f32 = 0.2;

/// How opaque a selected atom's veil is, over the atom's own fill.
const ATOM_OVERLAY_ALPHA: f32 = 0.4;

/// Behind the text, for the selection of text and the marks' bars.
const BEHIND: i32 = -1;

/// Behind the selection, for the marks' fills.
const FILL_Z: i32 = -2;

/// In front of the atoms, for the caret and the veils.
const FRONT: i32 = 1;

fn overlay(z: i32, parent: Entity) -> impl bevy::ecs::bundle::Bundle {
    (
        // Positioned at the origin, for the first move to start
        // there.
        Node {
            position_type: PositionType::Absolute,
            left: px(0.0),
            top: px(0.0),
            width: px(0.0),
            height: px(0.0),
            ..Node::default()
        },
        BackgroundColor(Color::NONE),
        Visibility::Hidden,
        ZIndex(z),
        Pickable::IGNORE,
        ChildOf(parent),
    )
}

pub(super) fn spawn_caret(world: &mut World, body: Entity) -> Entity {
    world.spawn(overlay(FRONT, body)).id()
}

/// How many shapes a field has ready when it is built. A shape
/// spawned while painting is drawn from the next frame, so the shapes
/// a field shows at first, such as a quote's bars, are spawned with
/// it.
const PRESPAWNED_SHAPES: usize = 8;

/// The shapes a field over `body` has ready when it is built.
pub(super) fn spawn_shapes(
    world: &mut World,
    body: Entity,
) -> Vec<Entity> {
    (0..PRESPAWNED_SHAPES)
        .map(|_| world.spawn(overlay(BEHIND, body)).id())
        .collect()
}

/// The box of `cursor`, as high as the text beside it: the line is
/// taller where an atom is, and the caret stays the height of its
/// text. `markers` are the indices of the atoms' markers, in order.
pub(super) fn caret_box<B: Brush>(
    cursor: &Cursor,
    layout: &Layout<B>,
    width: f32,
    markers: impl IntoIterator<Item = usize>,
) -> BoundingBox {
    let mut area = cursor.geometry(layout, width);
    // With nothing before it on its line, the caret is positioned by
    // the cluster after it, which for an atom is its marker, after
    // its box. It goes before the box.
    let [before, _] = cursor.logical_clusters(layout);
    let atom = markers
        .into_iter()
        .position(|marker| marker == cursor.index());
    if let Some(atom) = atom
        && before.is_none_or(|before| before.is_end_of_line())
        && let Some(x) = inline_boxes(layout).nth(atom).map(|b| b.x)
    {
        area.x1 = f64::from(x) + area.width();
        area.x0 = f64::from(x);
    }
    let middle = ((area.y0 + area.y1) / 2.0) as f32;
    let line = layout.lines().find(|line| {
        let line = line.metrics();
        line.block_min_coord <= middle
            && middle < line.block_max_coord
    });
    // The tallest text on the line, as hidden text is laid out tiny.
    let run = line.as_ref().and_then(|line| {
        line.runs().map(|run| *run.metrics()).reduce(|tall, run| {
            if run.ascent + run.descent > tall.ascent + tall.descent {
                run
            } else {
                tall
            }
        })
    });
    if let Some(line) = line
        && let Some(run) = run
    {
        let line = line.metrics();
        area.y0 = f64::from(line.baseline - run.ascent);
        area.y1 = f64::from(line.baseline + run.descent);
    }
    area
}

/// The shapes `marks` draw along the lines of `layout`, whose text
/// is `width` wide, in the layout's pixels, `scale` logical pixels
/// to one.
fn mark_shapes<B: Brush>(
    marks: &[Mark],
    layout: &Layout<B>,
    width: f32,
    scale: f32,
) -> Vec<(Rect, Color, i32)> {
    let mut shapes = Vec::new();
    for mark in marks.iter().filter(|mark| !mark.range.is_empty()) {
        let Range { start, end } = mark.range;
        let mark_selection = Selection::new(
            Cursor::from_byte_index(
                layout,
                start,
                Affinity::Downstream,
            ),
            Cursor::from_byte_index(layout, end, Affinity::Upstream),
        );
        let mut lines = Vec::<(usize, f32, f32)>::new();
        mark_selection.geometry_with(layout, |bounds, line| {
            if lines.last().is_none_or(|(last, ..)| *last != line) {
                lines.push((
                    line,
                    bounds.y0 as f32,
                    bounds.y1 as f32,
                ));
            }
        });
        for (_, top, bottom) in lines {
            match mark.kind {
                MarkKind::Bar { color, x, width } => shapes.push((
                    Rect::new(
                        x / scale,
                        top,
                        (x + width) / scale,
                        bottom,
                    ),
                    color,
                    BEHIND,
                )),
                MarkKind::Fill(color) => shapes.push((
                    Rect::new(0.0, top, width, bottom),
                    color,
                    FILL_Z,
                )),
                _ => {}
            }
        }
    }
    shapes
}

/// The inline boxes of `layout`, in order.
fn inline_boxes<B: Brush>(
    layout: &Layout<B>,
) -> impl Iterator<Item = PositionedInlineBox> + '_ {
    layout.lines().flat_map(|line| {
        line.items().filter_map(|item| match item {
            PositionedLayoutItem::InlineBox(placed) => Some(placed),
            PositionedLayoutItem::GlyphRun(_) => None,
        })
    })
}

fn rect_of(bounds: BoundingBox) -> Rect {
    Rect::new(
        bounds.x0 as f32,
        bounds.y0 as f32,
        bounds.x1 as f32,
        bounds.y1 as f32,
    )
}

/// What painting a caret or a shape reads and writes of its node.
type Shape = (
    &'static mut Node,
    &'static mut Visibility,
    &'static mut InheritedVisibility,
    &'static mut BackgroundColor,
    &'static mut ZIndex,
    &'static mut ComputedNode,
    &'static mut UiGlobalTransform,
);

pub(super) fn paint(
    mut fields: Query<(&mut RichField, Has<Focused>)>,
    texts: Query<(
        &DrawnLayout,
        &TextLayoutInfo,
        &ComputedNode,
        &TextFont,
        &ChildOf,
        &InheritedVisibility,
    )>,
    mut nodes: Query<Shape, Without<DrawnLayout>>,
    atom_boxes: Query<&AtomBox>,
    time: Option<Res<Time<Real>>>,
    mut commands: Commands,
) {
    for (mut field, focused) in &mut fields {
        let field = field.bypass_change_detection();
        field.next_blink = None;
        let Ok((
            drawn_layout,
            info,
            text,
            font,
            parent,
            text_visibility,
        )) = texts.get(field.text)
        else {
            continue;
        };
        let layout = &drawn_layout.0;
        if field.is_stale(layout) {
            continue;
        }
        let scale = text.inverse_scale_factor();
        let selection = field.selection(layout);
        let mut shapes = mark_shapes(
            &field.marks_in_layout(),
            layout,
            text.size().x,
            scale,
        );
        let mut caret = None;
        if focused && field.preedit.is_none() {
            if selection.is_collapsed() {
                let size = match font.font_size {
                    FontSize::Px(size) => size,
                    _ => 0.0,
                };
                let width = CARET_WIDTH * size / scale;
                let since =
                    time.as_ref().map_or(Duration::ZERO, |time| {
                        time.elapsed()
                            .saturating_sub(field.caret_moved_at)
                    });
                let blinks =
                    (since.as_nanos() / BLINK.as_nanos()) as u32;
                field.next_blink =
                    Some(field.caret_moved_at + BLINK * (blinks + 1));
                if blinks.is_multiple_of(2) {
                    let mut rect = rect_of(caret_box(
                        &selection.focus(),
                        layout,
                        width,
                        field.content.markers(),
                    ));
                    // An empty text is not laid out in the field's
                    // font, so its line is not the caret's.
                    if field.is_empty() {
                        rect.min.y = 0.0;
                        rect.max.y =
                            rounded_line_height(size) / scale;
                    }
                    // After spaces at the end of a line, the caret is
                    // positioned past the text's box: it stays at its
                    // edge.
                    let max_x =
                        (text.size().x - rect.width()).max(0.0);
                    let x = rect.min.x.clamp(0.0, max_x);
                    rect = Rect::new(
                        x,
                        rect.min.y,
                        x + rect.width(),
                        rect.max.y,
                    );
                    caret = Some(rect);
                }
            } else {
                let fill = field.selection_color;
                // A line selected to its end extends as far as the
                // layout could, past the text's box, which clips only
                // what it scrolls.
                let text_width = text.size().x;
                selection.geometry_with(layout, |bounds, _| {
                    let mut rect = rect_of(bounds);
                    rect.min.x = rect.min.x.clamp(0.0, text_width);
                    rect.max.x =
                        rect.max.x.clamp(rect.min.x, text_width);
                    shapes.push((rect, fill, BEHIND));
                });
                let range = selection.text_range();
                let atom_overlay =
                    fill.with_alpha(ATOM_OVERLAY_ALPHA);
                let atoms = field.content.atoms().iter();
                for ((at, _), (entity, _, rect)) in
                    atoms.zip(&info.inline_boxes)
                {
                    if range.contains(at) {
                        let chip = atom_boxes
                            .get(*entity)
                            .map_or(*rect, |held| held.view_rect);
                        shapes.push((chip, atom_overlay, FRONT));
                    }
                }
            }
        }
        while field.selection_shapes.len() < shapes.len() {
            let entity =
                commands.spawn(overlay(BEHIND, parent.parent())).id();
            field.selection_shapes.push(entity);
        }
        for (index, &entity) in
            field.selection_shapes.iter().enumerate()
        {
            let Ok((
                mut node,
                mut visibility,
                mut inherited_visibility,
                mut fill,
                mut z,
                mut computed,
                mut transform,
            )) = nodes.get_mut(entity)
            else {
                continue;
            };
            let shape = shapes.get(index);
            if let Some(&(rect, color, z_index)) = shape {
                set_rect(
                    &mut node,
                    &mut computed,
                    &mut transform,
                    Rect {
                        min: rect.min * scale,
                        max: rect.max * scale,
                    },
                );
                fill.set_if_neq(BackgroundColor(color));
                z.set_if_neq(ZIndex(z_index));
            }
            set_visible(
                &mut visibility,
                &mut inherited_visibility,
                shape.is_some(),
                *text_visibility,
            );
        }
        if let Ok((
            mut node,
            mut visibility,
            mut inherited_visibility,
            mut fill,
            _,
            mut computed,
            mut transform,
        )) = nodes.get_mut(field.caret)
        {
            if let Some(rect) = caret {
                set_rect(
                    &mut node,
                    &mut computed,
                    &mut transform,
                    Rect {
                        min: rect.min * scale,
                        max: rect.max * scale,
                    },
                );
                fill.set_if_neq(BackgroundColor(field.caret_color));
            }
            set_visible(
                &mut visibility,
                &mut inherited_visibility,
                caret.is_some(),
                *text_visibility,
            );
        }
    }
}

/// Keeps the input method enabled while a field has the focus, with
/// its candidates under the caret.
pub(super) fn ime_window(
    fields: Query<&RichField>,
    focus: Res<InputFocus>,
    texts: Query<(
        &DrawnLayout,
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiRenderTargetInfo,
    )>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    ui_scale: Option<Res<UiScale>>,
    mut enabled: Local<bool>,
) {
    let Ok(mut window) = windows.single_mut() else {
        return;
    };
    let Some(field) =
        focus.get().and_then(|node| fields.get(node).ok())
    else {
        if *enabled {
            window.ime_enabled = false;
            *enabled = false;
        }
        return;
    };
    *enabled = true;
    if !window.ime_enabled {
        window.ime_enabled = true;
    }
    let Ok((drawn_layout, node, transform, target)) =
        texts.get(field.text)
    else {
        return;
    };
    let layout = &drawn_layout.0;
    if field.is_stale(layout) {
        return;
    }
    let area = caret_box(
        &field.selection(layout).focus(),
        layout,
        1.0,
        field.content.markers(),
    );
    let local = Vec2::new(area.x0 as f32, area.y1 as f32)
        + node.content_box().min;
    let position = transform.affine().transform_point2(local)
        * ui_scale.map_or(1.0, |scale| scale.0)
        / target.scale_factor();
    if window.ime_position != position {
        window.ime_position = position;
    }
}
