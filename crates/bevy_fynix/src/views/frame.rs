//! A box of bevy_ui layout.

use bevy::color::Color;
use bevy::ecs::entity::Entity;
use bevy::ecs::world::World;
use bevy::ui::{
    AlignItems, AlignSelf, BackgroundColor, BorderColor,
    BorderRadius, Display, FlexDirection, JustifyContent, Overflow,
    OverflowClipMargin, PositionType, UiRect, Val,
};
use fynix::element;

use crate::patch::*;
use crate::prop::Prop;
use crate::state::own_when;
use crate::tokens::SpacingTokens;
use crate::transition::{blend_color, blend_f32};
use crate::{Bevy, Styled};

/// A bevy_ui [`Node`](bevy::ui::Node) with a fill and a border,
/// with no child views of its own.
///
/// Each prop is written on its own, and only when it changes, so
/// whatever else edits the node keeps the fields a frame's props did
/// not just write.
#[element(backend = Bevy, theme = SpacingTokens, prepare = prepare)]
pub struct Frame {
    #[elem(patch = PatchDirection)]
    pub direction: Prop<FlexDirection>,
    /// Between children, along both axes. The theme's gap when
    /// unset.
    #[elem(default = theme.gap(), patch = PatchGap)]
    pub gap: Prop<f32>,
    #[elem(patch = PatchPadding)]
    pub padding: Prop<UiRect>,
    #[elem(patch = PatchMargin)]
    pub margin: Prop<UiRect>,
    #[elem(patch = PatchWidth)]
    pub width: Prop<Val>,
    #[elem(patch = PatchHeight)]
    pub height: Prop<Val>,
    /// The minimum `width` can shrink to. `px(0.0)` lets a flex item
    /// shrink below its content.
    #[elem(patch = PatchMinWidth)]
    pub min_width: Prop<Val>,
    #[elem(patch = PatchMinHeight)]
    pub min_height: Prop<Val>,
    #[elem(patch = PatchMaxWidth)]
    pub max_width: Prop<Val>,
    #[elem(patch = PatchMaxHeight)]
    pub max_height: Prop<Val>,
    #[elem(patch = PatchGrow)]
    pub grow: Prop<f32>,
    #[elem(default = 1.0, patch = PatchShrink)]
    pub shrink: Prop<f32>,
    #[elem(patch = PatchJustify)]
    pub justify: Prop<JustifyContent>,
    #[elem(patch = PatchAlign)]
    pub align: Prop<AlignItems>,
    /// Where this frame sits across its parent's main axis, in place
    /// of the parent's `align`: the first line of a row of several
    /// lines is `AlignSelf::FlexStart`.
    #[elem(patch = PatchAlignSelf)]
    pub align_self: Prop<AlignSelf>,
    /// Absolute for a frame that positions itself, with `inset`
    /// setting where.
    #[elem(patch = PatchPosition)]
    pub position: Prop<PositionType>,
    /// How far each edge is from the parent's, for an absolute
    /// frame. `Auto` on an edge leaves that one to the layout.
    #[elem(default = UiRect::all(Val::Auto), patch = PatchInset)]
    pub inset: Prop<UiRect>,
    #[elem(patch = PatchOverflow)]
    pub overflow: Prop<Overflow>,
    /// The box what overflows is clipped to. The padding box when
    /// unset.
    #[elem(patch = PatchClipMargin)]
    pub clip_margin: Prop<OverflowClipMargin>,
    /// `Display::None` hides it and takes it out of the layout.
    #[elem(patch = PatchDisplay)]
    pub display: Prop<Display>,
    /// Transparent when unset, for a frame that only needs the
    /// layout.
    #[elem(default = Color::NONE, patch = PatchFill, blend = blend_color)]
    pub fill: Prop<Color>,
    #[elem(patch = PatchRadius, blend = blend_f32)]
    pub radius: Prop<f32>,
    /// Independent corners, which override `radius` while set.
    #[elem(default = NO_CORNERS, patch = PatchCorners)]
    pub corners: Prop<BorderRadius>,
    /// The width of a border on every edge. It requires
    /// `border_color` to be visible.
    #[elem(patch = PatchBorder, blend = blend_f32)]
    pub border: Prop<f32>,
    #[elem(
        default = Color::NONE,
        patch = PatchBorderColor,
        blend = blend_color
    )]
    pub border_color: Prop<Color>,
    /// Its position in the window's stacking order, for a frame that
    /// has to be above nodes it is not a descendant of. `None`, as
    /// when unset, leaves it in its parent's.
    #[elem(patch = PatchZIndex)]
    pub z: Prop<Option<i32>>,
    /// How opaque it is, 1.0 when unset.
    #[elem(default = 1.0, patch = PatchOpacity, blend = blend_f32)]
    pub opacity: Prop<f32>,
    /// The factor it is scaled by around its centre after layout,
    /// 1.0 when unset. Its children are scaled with it.
    #[elem(default = 1.0, patch = PatchScale, blend = blend_f32)]
    pub scale: Prop<f32>,
}

pub fn frame() -> Frame {
    Frame::unset()
}

fn prepare(world: &mut World, node: Entity) {
    world.entity_mut(node).insert((
        BackgroundColor(Color::NONE),
        BorderColor::all(Color::NONE),
        Paint::default(),
        Rounding::default(),
    ));
}

own_when!(Frame);

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::color::Alpha;
    use bevy::ecs::resource::Resource;
    use bevy::ui::{BorderRadius, Node, px};

    use super::*;
    use crate::tests::{Plain, app};
    use crate::tokens::MotionTokens;
    use crate::{ScopedExt, mount};

    fn ui(app: &App, node: Entity) -> &Node {
        app.world().get::<Node>(node).expect("a node")
    }

    fn fill(app: &App, node: Entity) -> Color {
        app.world().get::<BackgroundColor>(node).unwrap().0
    }

    #[test]
    fn corners_override_the_radius_whichever_is_written_last() {
        let mut app = app();
        let left = BorderRadius::left(px(8.0));
        let node = mount::<Plain>(
            app.world_mut(),
            frame().corners(left).radius(2.0),
        );
        let plain =
            mount::<Plain>(app.world_mut(), frame().radius(2.0));

        assert_eq!(ui(&app, node).border_radius, left);
        assert_eq!(
            ui(&app, plain).border_radius,
            BorderRadius::all(px(2.0)),
            "unset corners use the radius"
        );
    }

    #[test]
    fn opacity_fades_the_fill_and_the_border() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            frame()
                .fill(Color::WHITE)
                .border_color(Color::WHITE)
                .opacity(0.5),
        );

        let half = Color::WHITE.with_alpha(0.5);
        assert_eq!(fill(&app, node), half);
        assert_eq!(
            app.world().get::<BorderColor>(node),
            Some(&BorderColor::all(half))
        );
    }

    #[derive(Resource)]
    struct Width(f32);

    #[test]
    fn a_bound_prop_is_rewritten_and_leaves_other_fields() {
        let mut app = app();
        app.insert_resource(Width(10.0));
        let node = mount::<Plain>(
            app.world_mut(),
            frame().width(crate::resource::<Width, _>(|wide| {
                px(wide.0)
            })),
        );
        app.world_mut().get_mut::<Node>(node).unwrap().padding =
            UiRect::all(px(7.0));

        app.world_mut().resource_mut::<Width>().0 = 20.0;
        app.update();

        assert_eq!(ui(&app, node).width, Val::Px(20.0));
        assert_eq!(ui(&app, node).padding, UiRect::all(Val::Px(7.0)));
    }

    #[test]
    fn a_frame_aligns_itself_apart_from_its_parents_align() {
        let mut app = app();
        let node = mount::<Plain>(
            app.world_mut(),
            frame().align_self(AlignSelf::FlexStart),
        );
        assert_eq!(ui(&app, node).align_self, AlignSelf::FlexStart);
    }

    #[derive(Resource)]
    struct Active(bool);

    #[test]
    fn under_a_transition_the_fill_eases_while_the_width_snaps() {
        let mut app = app();
        app.insert_resource(Active(false));
        let toggled =
            |on: Color, off: Color| {
                crate::resource::<Active, _>(move |lit| {
                    if lit.0 { on } else { off }
                })
            };
        let node = mount::<Plain>(
            app.world_mut(),
            frame()
                .fill(toggled(Color::WHITE, Color::BLACK))
                .width(crate::resource::<Active, _>(|lit| {
                    px(if lit.0 { 20.0 } else { 10.0 })
                }))
                .transition(Plain::interact),
        );

        app.world_mut().resource_mut::<Active>().0 = true;
        app.update();

        assert_eq!(ui(&app, node).width, Val::Px(20.0), "at once");
        assert_eq!(
            fill(&app, node),
            blend_color(&Color::BLACK, &Color::WHITE, 0.5),
            "50ms of 100ms"
        );
    }
}
