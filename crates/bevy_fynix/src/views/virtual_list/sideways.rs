//! One sideways scroll shared by every row of a virtual list.

use core::ops::Range;

use bevy::ecs::change_detection::Mut;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::system::Query;
use bevy::ui::{
    ComputedNode, Node, Overflow, ScrollPosition, UiTransform, Val,
    Val2, percent, px,
};

use super::{
    RowSlot, SlotState, VirtualList, VirtualListView, reveal,
};
use crate::prop::Prop;
use crate::{AnyView, Bevy, Cx};

impl<R> VirtualListView<R> {
    /// Lets the list scroll sideways while `on` is true, by one
    /// offset for every row and with one bar. Only the
    /// [`RowSlot::horizontal_scroll`] cells of a row move. The list
    /// scrolls as far as the content of the widest such cell of any
    /// row laid out so far overflows its cell, so a wide row that
    /// scrolls out of sight keeps the range. A change in the area's
    /// width resets the overflow of the rows out of sight until they
    /// are visible again.
    ///
    /// Turning it off or on keeps the first visible row in place and
    /// resets how far rows overflow and the heights they were laid
    /// out at, which wrapping changes.
    pub fn horizontal_scroll(
        mut self,
        on: impl Into<Prop<bool>>,
    ) -> Self {
        self.horizontal_scroll = on.into();
        self
    }
}

impl RowSlot {
    /// A cell of the row that clips `content` to the room the row
    /// leaves it. While the list scrolls
    /// [sideways](VirtualListView::horizontal_scroll), `content` keeps its own
    /// width and moves with the list's sideways offset, and the rest
    /// of the row stays. Otherwise `content` is sized to the cell's
    /// width, so text that wraps wraps inside it.
    pub fn horizontal_scroll<T: 'static>(
        self,
        content: AnyView<Bevy, T>,
    ) -> AnyView<Bevy, T> {
        AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
            let cell = cx.spawn();
            *cx.world.get_mut::<Node>(cell).expect("a node") = Node {
                flex_grow: 1.0,
                flex_basis: px(0.0),
                min_width: px(0.0),
                overflow: Overflow::clip_x(),
                ..Node::default()
            };
            let scrolls_x = cx
                .world
                .get::<VirtualList>(self.list)
                .is_some_and(|list| list.widths.is_some());
            let content_node = cx.under(cell, Cx::spawn);
            let mut node = cx.world.entity_mut(content_node);
            node.insert(HorizontalScrollContent(self));
            fit(
                &mut node.get_mut::<Node>().expect("a node"),
                scrolls_x,
            );
            cx.under(content_node, |cx| cx.build(content));
            cell
        })
    }
}

impl VirtualList {
    /// Scrolls sideways as little as shows `x` of the rows'
    /// [`horizontal_scroll`](RowSlot::horizontal_scroll) content, in pixels from its
    /// left, at the next update. A range wider than the cells scrolls
    /// as little as fills them with it. It goes no further than the
    /// widest row laid out so far overflows, and is applied again
    /// each frame until the offset is unchanged from the frame
    /// before, so a row that grows wide in the same frame is shown. A
    /// sideways scroll before then cancels it. It does nothing unless
    /// the list scrolls [sideways](VirtualListView::horizontal_scroll).
    pub fn scroll_x_into_view(&mut self, x: Range<f32>) {
        if self.widths.is_some() {
            self.reveal_x = Some(RevealX {
                x: (x.start, x.end),
                placed: None,
            });
        }
    }
}

/// The node under a [`RowSlot::horizontal_scroll`] cell that moves
/// with the list's sideways offset, and the slot it is in.
#[derive(Component)]
pub(super) struct HorizontalScrollContent(RowSlot);

/// Sizes a moved node to its content while the list scrolls sideways
/// and to its cell otherwise. Takes the `Mut`, not `&mut Node`, so a
/// node that already fits is not marked changed: a changed `Node`
/// makes bevy_ui lay it out again.
pub(super) fn fit(node: &mut Mut<Node>, scrolls_x: bool) {
    let (width, shrink) = if scrolls_x {
        (Val::Auto, 0.0)
    } else {
        (percent(100.0), 1.0)
    };
    if node.width != width || node.flex_shrink != shrink {
        node.width = width;
        node.flex_shrink = shrink;
    }
}

/// A pending sideways scroll into view: the span of the content to
/// show, and where the frame before left the offset, `None` on the
/// frame it was requested.
#[derive(Clone, Copy)]
pub(super) struct RevealX {
    x: (f32, f32),
    placed: Option<f32>,
}

/// How far each row's sideways content overflows its cell, and the
/// most of any, which is how far the list scrolls sideways.
#[derive(Default)]
pub(super) struct Overflows {
    per_row: Vec<f32>,
    max: f32,
}

impl Overflows {
    pub(super) fn reset(&mut self) {
        self.per_row.fill(0.0);
        self.max = 0.0;
    }

    fn set(&mut self, index: usize, by: f32) {
        let Some(at) = self.per_row.get_mut(index) else {
            return;
        };
        let was = core::mem::replace(at, by);
        if by >= self.max {
            self.max = by;
        } else if was == self.max {
            self.max = self.compute_max();
        }
    }

    pub(super) fn splice(
        &mut self,
        at: usize,
        removed: usize,
        inserted: usize,
    ) {
        let Some(gone) = self.per_row.get(at..at + removed) else {
            return;
        };
        let widest = self.max > 0.0 && gone.contains(&self.max);
        self.per_row.splice(
            at..at + removed,
            core::iter::repeat_n(0.0, inserted),
        );
        if widest {
            self.max = self.compute_max();
        }
    }

    pub(super) fn resize(&mut self, count: usize) {
        let shrinks = count < self.per_row.len();
        self.per_row.resize(count, 0.0);
        if shrinks {
            self.max = self.compute_max();
        }
    }

    fn compute_max(&self) -> f32 {
        self.per_row.iter().copied().fold(0.0, f32::max)
    }
}

/// The moved node of every sideways cell, with its cell, its laid-out
/// size and the transform that moves it.
pub(super) type Cells<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static HorizontalScrollContent,
        &'static ChildOf,
        &'static ComputedNode,
        &'static mut UiTransform,
    ),
>;

/// How far each built row's sideways content overflows its cell, in
/// logical px, and the cells' width.
pub(super) fn overflows(
    list: Entity,
    slots: &[SlotState],
    cells: &Cells,
    nodes: &Query<(&ComputedNode, &mut Node)>,
    scale: f32,
) -> (Vec<(usize, f32)>, Option<f32>) {
    let mut row_overflows = vec![None::<f32>; slots.len()];
    let mut width = None;
    for (_, cell, parent, content, _) in cells {
        let RowSlot {
            list: slot_list,
            slot,
        } = cell.0;
        let Ok((room, _)) = nodes.get(parent.parent()) else {
            continue;
        };
        if slot_list != list || room.size().x <= 0.0 {
            continue;
        }
        let cell_width = room.content_box().width();
        width = Some(cell_width * scale);
        let by = (content.size().x - cell_width).max(0.0) * scale;
        if let Some(most) = row_overflows.get_mut(slot) {
            *most = Some(most.map_or(by, |most| most.max(by)));
        }
    }
    let row_overflows = row_overflows
        .into_iter()
        .zip(slots)
        .filter_map(|(by, placed)| Some((placed.index?, by?)))
        .collect();
    (row_overflows, width)
}

/// Places the list's sideways offset: within how far the rows laid
/// out so far overflow, moved the least for a pending reveal.
/// Moves every sideways cell's content by it and sizes it to fit.
/// Returns the spacer's width, so the bar spans the overflow.
pub(super) fn place_x(
    list: Entity,
    state: &mut VirtualList,
    position: &mut Mut<ScrollPosition>,
    view_width: f32,
    row_overflows: Vec<(usize, f32)>,
    cells: &mut Cells,
    nodes: &mut Query<(&ComputedNode, &mut Node)>,
) -> Val {
    let mut width = percent(100.0);
    let mut x = 0.0;
    let revealing = state.reveal_x.take();
    let cell_width = state.cell_width.unwrap_or(view_width);
    let widest = state.widths.as_mut().map(|widths| {
        for (index, by) in row_overflows {
            widths.set(index, by);
        }
        widths.max
    });
    if let Some(widest) = widest {
        x = position.x.clamp(0.0, widest);
        if let Some(revealing) = revealing
            && revealing
                .placed
                .is_none_or(|placed| placed == position.x)
        {
            let span =
                (f64::from(revealing.x.0), f64::from(revealing.x.1));
            x = (reveal(f64::from(x), span, f64::from(cell_width))
                as f32)
                .clamp(0.0, widest);
            if revealing.placed != Some(x) {
                state.reveal_x = Some(RevealX {
                    placed: Some(x),
                    ..revealing
                });
            }
        }
        width = px(view_width + widest);
    }
    if position.x != x {
        position.x = x;
    }
    let shift = Val2::px(-x, 0.0);
    let scrolls_x = state.widths.is_some();
    for (moved, cell, _, _, mut transform) in cells {
        if cell.0.list != list {
            continue;
        }
        if transform.translation != shift {
            transform.translation = shift;
        }
        if let Ok((_, mut node)) = nodes.get_mut(moved) {
            fit(&mut node, scrolls_x);
        }
    }
    width
}
