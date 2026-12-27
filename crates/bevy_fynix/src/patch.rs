//! How each prop is written onto its entity: one [`Patch`] per prop,
//! named by the prop's `#[elem(patch = ..)]`.
//!
//! [`Patch`]: fynix::Patch

use bevy::color::Color;
use bevy::ecs::component::{Component, Mutable};
use bevy::ecs::world::EntityWorldMut;
use bevy::math::{Rot2, Vec2};
use bevy::text::TextColor;
use bevy::ui::widget::ImageNode;
use bevy::ui::{
    AlignItems, AlignSelf, BackgroundColor, BorderColor,
    BorderRadius, CornerRadius, Display, FlexDirection, FlexWrap,
    GlobalZIndex, JustifyContent, Overflow, OverflowClipMargin,
    PositionType, UiRect, UiTransform, Val, px,
};

use crate::visual::with_opacity;

/// A [`Patch`](fynix::Patch) that edits the entity, if it is still
/// there.
macro_rules! patch {
    (
        $(#[$meta:meta])*
        $name:ident, $ty:ty, |$entity:ident, $value:ident| $body:expr
    ) => {
        $(#[$meta])*
        pub struct $name;

        impl fynix::Patch<$crate::Bevy, $ty> for $name {
            fn patch(
                world: &mut bevy::ecs::world::World,
                node: bevy::ecs::entity::Entity,
                $value: &$ty,
            ) {
                if let Ok(mut $entity) = world.get_entity_mut(node) {
                    $body
                }
            }
        }
    };
}

/// A [`patch!`] that sets one field of the entity's
/// [`Node`](bevy::ui::Node).
macro_rules! node_patch {
    (
        $(#[$meta:meta])*
        $name:ident, $ty:ty, |$ui:ident, $value:ident| $body:expr
    ) => {
        $crate::patch::patch!(
            $(#[$meta])*
            $name, $ty, |entity, $value| {
                if let Some(mut $ui) =
                    entity.get_mut::<bevy::ui::Node>()
                {
                    $body
                }
            }
        );
    };
}

/// A [`node_patch!`] for a field that determines how much space the
/// node occupies, which a hold or a collapse writes instead while it
/// runs. A held node stores the value for when it is released.
macro_rules! size_patch {
    (
        $(#[$meta:meta])*
        $name:ident, $ty:ty, |$ui:ident, $value:ident| $body:expr
    ) => {
        $crate::patch::patch!(
            $(#[$meta])*
            $name, $ty, |entity, $value| {
                let held = $crate::leave::write_held(
                    &mut entity,
                    |$ui: &mut bevy::ui::Node| {
                        $body;
                    },
                );
                if !held
                    && !entity.contains::<$crate::leave::Collapsing>()
                    && let Some(mut $ui) =
                        entity.get_mut::<bevy::ui::Node>()
                {
                    $body
                }
            }
        );
    };
}

pub(crate) use patch;

node_patch!(PatchDirection, FlexDirection, |ui, v| ui
    .flex_direction =
    *v);
node_patch!(PatchGap, f32, |ui, v| {
    ui.row_gap = px(*v);
    ui.column_gap = px(*v);
});
size_patch!(PatchPadding, UiRect, |ui, v| ui.padding = *v);
size_patch!(PatchMargin, UiRect, |ui, v| ui.margin = *v);
size_patch!(PatchWidth, Val, |ui, v| ui.width = *v);
size_patch!(PatchHeight, Val, |ui, v| ui.height = *v);
size_patch!(PatchMinWidth, Val, |ui, v| ui.min_width = *v);
size_patch!(PatchMinHeight, Val, |ui, v| ui.min_height = *v);
node_patch!(PatchMaxWidth, Val, |ui, v| ui.max_width = *v);
node_patch!(PatchMaxHeight, Val, |ui, v| ui.max_height = *v);
node_patch!(PatchFlexWrap, FlexWrap, |ui, v| ui.flex_wrap = *v);
node_patch!(PatchGrow, f32, |ui, v| ui.flex_grow = *v);
size_patch!(PatchShrink, f32, |ui, v| ui.flex_shrink = *v);
node_patch!(PatchJustify, JustifyContent, |ui, v| ui
    .justify_content =
    *v);
node_patch!(PatchAlign, AlignItems, |ui, v| ui.align_items = *v);
node_patch!(PatchAlignSelf, AlignSelf, |ui, v| ui.align_self = *v);
size_patch!(PatchPosition, PositionType, |ui, v| ui.position_type =
    *v);
size_patch!(PatchInset, UiRect, |ui, v| {
    ui.left = v.left;
    ui.right = v.right;
    ui.top = v.top;
    ui.bottom = v.bottom;
});
size_patch!(PatchOverflow, Overflow, |ui, v| ui.overflow = *v);
node_patch!(PatchClipMargin, OverflowClipMargin, |ui, v| ui
    .overflow_clip_margin =
    *v);
node_patch!(PatchDisplay, Display, |ui, v| ui.display = *v);
node_patch!(PatchBorder, f32, |ui, v| ui.border =
    UiRect::all(px(*v)));
size_patch!(
    /// A square: one value for both sides.
    PatchSquare,
    f32,
    |ui, v| {
        ui.width = px(*v);
        ui.height = px(*v);
    }
);

patch!(
    /// `None` leaves the node in its parent's stack.
    PatchZIndex,
    Option<i32>,
    |entity, v| {
        match v {
            Some(z) => entity.insert(GlobalZIndex(*z)),
            None => entity.remove::<GlobalZIndex>(),
        };
    }
);

/// The value of a corners prop that is left unset.
pub const NO_CORNERS: BorderRadius = {
    let unset = CornerRadius::all(Val::Auto);
    BorderRadius {
        top_left: unset,
        top_right: unset,
        bottom_right: unset,
        bottom_left: unset,
    }
};

/// The rounding assigned to a node, stored so `radius` and `corners`
/// can be written in any order: the corners take precedence while
/// they are set.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Rounding {
    pub radius: f32,
    pub corners: Option<BorderRadius>,
}

/// Edits the entity's `C` and returns it, adding one first if it has
/// none.
fn update<C>(
    entity: &mut EntityWorldMut,
    edit: impl FnOnce(&mut C),
) -> C
where
    C: Component<Mutability = Mutable> + Copy + Default,
{
    if let Some(mut component) = entity.get_mut::<C>() {
        edit(&mut component);
        return *component;
    }
    let mut component = C::default();
    edit(&mut component);
    entity.insert(component);
    component
}

/// Edits the entity's [`Rounding`], then writes it to the node.
fn update_rounding(
    entity: &mut EntityWorldMut,
    edit: impl FnOnce(&mut Rounding),
) {
    let rounding = update(entity, edit);
    if let Some(mut ui) = entity.get_mut::<bevy::ui::Node>() {
        ui.border_radius = rounding
            .corners
            .unwrap_or(BorderRadius::all(px(rounding.radius)));
    }
}

patch!(PatchRadius, f32, |entity, v| {
    update_rounding(&mut entity, |rounding| rounding.radius = *v);
});
patch!(
    /// [`NO_CORNERS`] leaves the node to its `radius`.
    PatchCorners,
    BorderRadius,
    |entity, v| {
        update_rounding(&mut entity, |rounding| {
            rounding.corners = (*v != NO_CORNERS).then_some(*v);
        });
    }
);

/// The colours an element draws with, before its opacity. Bevy has no
/// opacity of its own for a node, so each colour is written with the
/// opacity multiplied into its alpha, and stored here to be written
/// again when the opacity changes.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub opacity: f32,
    pub fill: Color,
    pub border: Color,
    /// The text colour, or an image's tint.
    pub foreground: Color,
    /// A colour an image is tinted with in place of `foreground`.
    pub tint: Option<Color>,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            fill: Color::NONE,
            border: Color::NONE,
            foreground: Color::NONE,
            tint: None,
        }
    }
}

/// Edits the entity's [`Paint`], then writes every colour it draws
/// with at the paint's opacity.
fn repaint(
    entity: &mut EntityWorldMut,
    edit: impl FnOnce(&mut Paint),
) {
    let Paint {
        opacity,
        fill,
        border,
        foreground,
        tint,
    } = update(entity, edit);
    if let Some(mut background) = entity.get_mut::<BackgroundColor>()
    {
        background.0 = with_opacity(fill, opacity);
    }
    if let Some(mut border_color) = entity.get_mut::<BorderColor>() {
        *border_color =
            BorderColor::all(with_opacity(border, opacity));
    }
    if let Some(mut text) = entity.get_mut::<TextColor>() {
        text.0 = with_opacity(foreground, opacity);
    }
    if let Some(mut image) = entity.get_mut::<ImageNode>() {
        image.color =
            with_opacity(tint.unwrap_or(foreground), opacity);
    }
}

patch!(PatchFill, Color, |entity, v| {
    repaint(&mut entity, |paint| paint.fill = *v);
});
patch!(PatchBorderColor, Color, |entity, v| {
    repaint(&mut entity, |paint| paint.border = *v);
});
patch!(
    /// A text's colour, or an image's tint.
    PatchForeground,
    Color,
    |entity, v| {
        repaint(&mut entity, |paint| paint.foreground = *v);
    }
);
patch!(
    /// An image's tint, left to its tone while `None`.
    PatchTint,
    Option<Color>,
    |entity, v| {
        repaint(&mut entity, |paint| paint.tint = *v);
    }
);
patch!(PatchOpacity, f32, |entity, v| {
    repaint(&mut entity, |paint| paint.opacity = *v);
});

patch!(PatchScale, f32, |entity, v| {
    update::<UiTransform>(&mut entity, |t| {
        t.scale = Vec2::splat(*v);
    });
});
patch!(
    /// Clockwise, in degrees.
    PatchRotation,
    f32,
    |entity, v| {
        // Bevy cannot clip a node that is rotated, and draws one in a
        // scroll area over what is beside it. A 180 degree rotation
        // of an image is the image flipped both ways, which it can
        // clip.
        let half_turns = *v / 180.0;
        let flipped =
            half_turns.fract() == 0.0 && half_turns as i64 % 2 != 0;
        let flips = entity.get_mut::<ImageNode>().map(|mut image| {
            image.flip_x = flipped;
            image.flip_y = flipped;
        });
        let rotation = if flips.is_some() && half_turns.fract() == 0.0
        {
            Rot2::IDENTITY
        } else {
            Rot2::degrees(*v)
        };
        update::<UiTransform>(&mut entity, |t| {
            t.rotation = rotation;
        });
    }
);
