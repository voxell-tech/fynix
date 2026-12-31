//! A label on one line that ends in an ellipsis where its room ends.
//!
//! Bevy lays the whole text out, and in the same frame the glyphs
//! without room are removed from what it draws. The text stays whole
//! for assistive technology.

use bevy::app::{App, PostUpdate};
use bevy::camera::visibility::Visibility;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::query::{Changed, Without};
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::Query;
use bevy::text::{
    ComputedTextBlock, LineBreak, TextFont, TextLayout,
    TextLayoutInfo,
};
use bevy::ui::widget::{Text, text_system};
use bevy::ui::{
    ComputedNode, FlexDirection, Node, Overflow, PositionType,
    UiSystems, px,
};
use parley::{Brush, Layout};

use crate::tokens::{SpacingTokens, TextTokens};
use crate::views::{Frame, FrameProps, Label};
use crate::{Bevy, Cx, Styled, View};

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (
            sync_font.before(UiSystems::Prepare),
            truncate.after(text_system),
        ),
    );
}

/// A [`Label`] on one line, in a [`Frame`] that clips it.
pub struct OneLine {
    pub frame: Frame,
    pub label: Label,
}

/// `label` on one line, which ends in an ellipsis when it does not
/// fit.
///
/// It is as wide as the label, and can shrink below that, such as in
/// a [`row`](super::row) with too little room. Assistive technology
/// reads the whole text. A text with a line break in it, or with
/// right-to-left script, is clipped without an ellipsis.
pub fn one_line(label: Label) -> OneLine {
    OneLine {
        frame: Frame::unset()
            .direction(FlexDirection::Row)
            .min_width(px(0.0))
            .overflow(Overflow::clip_x()),
        label,
    }
}

impl FrameProps for OneLine {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

impl<T> View<Bevy, T> for OneLine
where
    T: TextTokens + SpacingTokens + Send + Sync + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let line = cx.build(self.frame);
        cx.under(line, |cx| {
            let label = cx.build(self.label.wrap(false));
            let ellipsis = cx.spawn();
            cx.world.entity_mut(ellipsis).insert((
                Text::new("\u{2026}"),
                TextLayout::linebreak(LineBreak::NoWrap),
                Node {
                    position_type: PositionType::Absolute,
                    ..Node::default()
                },
                Visibility::Hidden,
            ));
            let mut label = cx.world.entity_mut(label);
            label.insert(Ellipsis(ellipsis));
            // It shrinks to the room in the line.
            if let Some(mut node) = label.get_mut::<Node>() {
                node.min_width = px(0.0);
            }
        });
        line
    }
}

/// On a label: the hidden text its ellipsis is copied from.
#[derive(Component)]
struct Ellipsis(Entity);

/// Sets the font of each ellipsis to that of its label.
fn sync_font(
    labels: Query<(&TextFont, &Ellipsis), Changed<TextFont>>,
    mut ellipses: Query<&mut TextFont, Without<Ellipsis>>,
) {
    for (font, ellipsis) in &labels {
        if let Ok(mut ellipsis) = ellipses.get_mut(ellipsis.0) {
            ellipsis.clone_from(font);
        }
    }
}

/// Replaces the glyphs that do not fit with an ellipsis. Bevy lays a
/// text out again whenever its node changes, so each run begins with
/// all the glyphs.
fn truncate(
    mut labels: Query<
        (
            &ComputedTextBlock,
            &ComputedNode,
            &mut TextLayoutInfo,
            &Ellipsis,
        ),
        Changed<TextLayoutInfo>,
    >,
    ellipses: Query<
        (&ComputedTextBlock, &TextLayoutInfo),
        Without<Ellipsis>,
    >,
) {
    for (block, node, mut drawn, ellipsis) in &mut labels {
        let Ok((ellipsis_block, ellipsis)) = ellipses.get(ellipsis.0)
        else {
            continue;
        };
        let (layout, ellipsis_layout) =
            (block.buffer(), ellipsis_block.buffer());
        let room = node.content_box().width();
        // The width of a node is rounded to whole pixels.
        if layout.width() <= room + 1.0 {
            continue;
        }
        let room = room - ellipsis_layout.width();
        let Some(end) = last_end(layout, room) else {
            continue;
        };
        let baseline_offset =
            baseline(layout) - baseline(ellipsis_layout);
        drawn.glyphs.truncate(end.glyphs);
        drawn.glyphs.extend(ellipsis.glyphs.iter().cloned().map(
            |mut glyph| {
                glyph.position.x += end.x;
                glyph.position.y += baseline_offset;
                glyph
            },
        ));
    }
}

/// A position at which a text can end.
#[derive(Clone, Copy, Default)]
struct End {
    /// The number of glyphs before it.
    glyphs: usize,
    x: f32,
}

/// The last position up to `room` at which the text can end: between
/// two clusters, which keep a letter with its accents, and not after
/// a space. `None` for a text that is only clipped.
fn last_end<B: Brush>(layout: &Layout<B>, room: f32) -> Option<End> {
    let line = layout.get(0).filter(|_| layout.len() == 1)?;
    if layout.is_rtl() || line.runs().any(|run| run.is_rtl()) {
        return None;
    }
    let (mut position, mut last) = (End::default(), End::default());
    let mut follows_space = false;
    for run in line.runs() {
        for cluster in run.clusters() {
            if position.x > room {
                return Some(last);
            }
            if !cluster.is_ligature_continuation() && !follows_space {
                last = position;
            }
            follows_space = cluster.is_space_or_nbsp();
            position.glyphs += cluster.glyphs().count();
            position.x += cluster.advance();
        }
    }
    Some(last)
}

/// The baseline of the first line of `layout`.
fn baseline<B: Brush>(layout: &Layout<B>) -> f32 {
    layout.get(0).map_or(0.0, |line| line.metrics().baseline)
}

#[cfg(test)]
mod tests {
    use bevy::asset::{AssetId, Assets};
    use bevy::ecs::hierarchy::Children;
    use bevy::text::{Font, PositionedGlyph, TextPlugin};

    use super::*;
    use crate::accessibility::read_under;
    use crate::mount;
    use crate::tests::Plain;
    use crate::tests::layout::laid_out_at;
    use crate::views::{button, label};

    const INTER: &[u8] =
        include_bytes!("../../../../assets/fonts/Inter.ttf");

    fn app() -> App {
        let mut app = laid_out_at(2.0);
        app.add_plugins(TextPlugin);
        app.world_mut()
            .resource_mut::<Assets<Font>>()
            .insert(
                AssetId::default(),
                Font::from_bytes(INTER.to_vec()),
            )
            .unwrap();
        app
    }

    /// Mounts `text` in a line of this width, and returns the line
    /// and its label.
    fn line(
        app: &mut App,
        text: &str,
        width: f32,
    ) -> (Entity, Entity) {
        let view = one_line(label(text)).width(px(width));
        let line = mount::<Plain>(app.world_mut(), view);
        app.update();
        app.update();
        let children = app.world().get::<Children>(line).unwrap();
        (line, children[0])
    }

    fn glyphs(app: &App, label: Entity) -> &[PositionedGlyph] {
        &app.world().get::<TextLayoutInfo>(label).unwrap().glyphs
    }

    /// Where the glyphs of `label` are.
    fn positions(app: &App, label: Entity) -> Vec<(f32, f32)> {
        glyphs(app, label)
            .iter()
            .map(|glyph| (glyph.position.x, glyph.position.y))
            .collect()
    }

    #[test]
    fn a_label_ends_in_an_ellipsis_in_any_room_it_does_not_fit() {
        let mut app = app();
        let text = "Titles that are too long";
        let (line, label) = line(&mut app, text, 300.0);
        let whole = positions(&app, label);
        assert_eq!(whole.len(), text.len());

        for width in 20..150 {
            app.world_mut().get_mut::<Node>(line).unwrap().width =
                px(width as f32);
            app.update();

            let shown = glyphs(&app, label);
            assert!(shown.len() <= text.len(), "at {width}");
            let last = shown.last().unwrap();
            let end =
                last.position.x + last.atlas_info.rect.width() / 2.0;
            let room = 2.0 * width as f32;
            assert!(end <= room, "{end} at {width}");
            assert!(end > room - 45.0, "{end} at {width}");

            app.world_mut().get_mut::<Node>(line).unwrap().width =
                px(300.0);
            app.update();
            assert_eq!(positions(&app, label), whole, "at {width}");
        }
    }

    #[test]
    fn the_ellipsis_is_in_the_font_of_the_label() {
        let mut app = app();
        let view =
            one_line(label("Titles").size(40.0)).width(px(60.0));
        let line = mount::<Plain>(app.world_mut(), view);
        app.update();
        app.update();

        let children = app.world().get::<Children>(line).unwrap();
        let [label, ellipsis] = children[..] else {
            panic!("a label and its ellipsis");
        };
        let font = |node| app.world().get::<TextFont>(node).unwrap();
        assert_eq!(font(ellipsis), font(label));
    }

    #[test]
    fn a_label_ends_neither_before_an_accent_nor_after_a_space() {
        let mut app = app();
        // The accents are combining characters. No single glyph has
        // an x with one.
        let text = "ax\u{301} e\u{301}e\u{301}";
        let (_, label) = line(&mut app, text, 300.0);
        let block =
            app.world().get::<ComputedTextBlock>(label).unwrap();
        let layout = block.buffer();
        let mut clusters = Vec::new();
        for run in layout.get(0).unwrap().runs() {
            clusters.extend(run.clusters().map(|cluster| {
                (cluster.text_range().start, cluster.glyphs().count())
            }));
        }

        let mut ends = (0..layout.width() as usize)
            .filter_map(|room| last_end(layout, room as f32))
            .map(|end| end.glyphs)
            .collect::<Vec<_>>();
        ends.dedup();

        // The space is at 4, and the letter after it at 5.
        let expected = [0, 1, 4, 8].map(|end| {
            clusters
                .iter()
                .filter(|(start, _)| *start < end)
                .map(|(_, glyphs)| glyphs)
                .sum::<usize>()
        });
        assert_eq!(ends, expected);
    }

    #[test]
    fn only_a_single_line_from_left_to_right_has_an_ellipsis() {
        let mut app = app();
        for text in ["one\nmore lines", "\u{5d0}\u{5d1}\u{5d2}"] {
            let (_, whole) = line(&mut app, text, 300.0);
            let (_, clipped) = line(&mut app, text, 5.0);
            assert_eq!(
                positions(&app, clipped),
                positions(&app, whole),
                "{text}"
            );
        }
    }

    #[test]
    fn a_truncated_label_names_a_button_by_its_whole_text() {
        let mut app = app();
        let text = "Titles that are too long";
        let view = button(one_line(label(text)).width(px(60.0)));
        let node = mount::<Plain>(app.world_mut(), view);
        app.update();
        app.update();

        let read = read_under(app.world(), node);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].name, text);
    }
}
