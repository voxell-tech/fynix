//! What views read from a theme, as small traits a theme implements.
//! A view bounds only the traits its defaults read, so it works under
//! any theme that implements them.

use bevy::color::{Color, Luminance};
pub use fynix::Curve;

/// How things move, as curves for a transition or a presence to pick:
/// `.transition(T::interact)`, `.presence(T::expand)`.
pub trait MotionTokens {
    /// Responding to the pointer: hover, press.
    fn interact(&self) -> Curve;
    /// Something opening or growing.
    fn expand(&self) -> Curve;
}

/// A text colour by role, so a view can request "dim" without
/// hard-coding what dim is in a given theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Body,
    /// Secondary or inactive text and icons.
    Dim,
    /// A fainter tier still, for a label beside a brighter one.
    Faint,
    /// What the eye should land on, and what is interactive.
    Accent,
    /// Text and icons drawn on a solid accent surface.
    OnAccent,
    /// Destructive actions, and errors.
    Critical,
    /// What is done: success, finished, approved. For icons, dots and
    /// bars: a theme may draw it where words would not read.
    Success,
    /// What was merged into something else. For marks, as `Success`.
    Merged,
    /// What is in progress or needs care: work under way, something
    /// pending, a limit near. For marks, as `Success`.
    Warning,
    /// Information: a note, a tip. For marks, as `Success`.
    Info,
    /// What waits for the user. For marks, as `Success`.
    Attention,
    /// What is at rest: a neutral mark, grey in every theme. For
    /// icons, dots and bars, as `Success`.
    Neutral,
    /// Words that name something exactly: a reference, an id, a link.
    /// Reads as text.
    Reference,
    /// Text and icons drawn on a solid surface of one of the
    /// statuses above.
    OnSolid,
    /// Words in the hue of `Success`, `Merged` or `Warning`, as
    /// `Critical` is for refusals: moved until they read, such as on
    /// a button tinted in that hue.
    SuccessText,
    MergedText,
    WarningText,
}

pub trait TextTokens {
    fn tone(&self, tone: Tone) -> Color;
    fn body_size(&self) -> f32;
    fn small_size(&self) -> f32;
}

pub trait SurfaceTokens {
    /// A filled control at rest.
    fn fill(&self) -> Color;
    /// What a surface transitions to under the pointer.
    fn hover(&self) -> Color;
    /// Panels and popups.
    fn panel(&self) -> Color;

    /// A surface while a pointer button is down on it. The hover
    /// surface, darker, unless a theme overrides it.
    fn pressed(&self) -> Color {
        self.hover().darker(0.1)
    }

    /// Dividers and borders. The hover surface unless a theme
    /// overrides it.
    fn hairline(&self) -> Color {
        self.hover()
    }

    /// The edge of a control, such as a slider's track. The hairline
    /// unless a theme overrides it.
    fn edge(&self) -> Color {
        self.hairline()
    }

    /// A slider's track. The fill unless a theme overrides it.
    fn slider_track(&self) -> Color {
        self.fill()
    }

    /// The border around a dock area. The hairline unless a theme
    /// overrides it.
    fn dock_edge(&self) -> Color {
        self.hairline()
    }

    /// A menu row under the pointer, on the menu's own surface. The
    /// hover surface unless a theme overrides it.
    fn menu_hover(&self) -> Color {
        self.hover()
    }

    /// A selected row's tint. The hover surface unless a theme
    /// overrides it.
    fn selection(&self) -> Color {
        self.hover()
    }

    /// What is current, such as the active dock tab. The fill unless
    /// a theme overrides it.
    fn current(&self) -> Color {
        self.fill()
    }

    /// A solid accent surface, such as the active segment. The
    /// selection tint unless a theme overrides it.
    fn accent(&self) -> Color {
        self.selection()
    }

    /// The accent surface under the pointer. The accent, lighter,
    /// unless a theme overrides it.
    fn accent_hover(&self) -> Color {
        self.accent().lighter(0.08)
    }

    /// The accent surface while pressed. The accent, darker, unless
    /// a theme overrides it.
    fn accent_pressed(&self) -> Color {
        self.accent().darker(0.1)
    }
}

pub trait SpacingTokens {
    fn gap(&self) -> f32;
    fn row_height(&self) -> f32;
    fn radius(&self) -> f32;

    /// The corner radius of a menu surface. The theme's radius unless
    /// a theme overrides it.
    fn menu_radius(&self) -> f32 {
        self.radius()
    }

    /// The space between a menu surface's edge and its rows.
    fn menu_padding(&self) -> f32 {
        4.0
    }

    /// The corner radius of a menu row. The theme's radius unless a
    /// theme overrides it.
    fn menu_item_radius(&self) -> f32 {
        self.radius()
    }

    /// The horizontal padding of a menu row. The theme's gap unless a
    /// theme overrides it.
    fn menu_item_padding(&self) -> f32 {
        self.gap()
    }

    /// A menu row's minimum height. The theme's row height unless a
    /// theme overrides it.
    fn menu_row_min_height(&self) -> f32 {
        self.row_height()
    }

    /// How close a menu may sit to the window's edge.
    fn menu_margin(&self) -> f32 {
        8.0
    }

    /// The least width of a menu's list.
    fn menu_min_width(&self) -> f32 {
        120.0
    }

    /// A divider's thickness.
    fn divider_thickness(&self) -> f32 {
        2.0
    }

    /// The thickness of the strip that grabs a divider, centred on
    /// it. Four times the divider's thickness unless a theme
    /// overrides it.
    fn divider_hit_thickness(&self) -> f32 {
        self.divider_thickness() * 4.0
    }

    /// The space at each side of a tab's content.
    fn tab_padding(&self) -> f32 {
        8.0
    }

    /// The space between two tabs.
    fn tab_gap(&self) -> f32 {
        2.0
    }

    /// The space between two dock areas, and between an area and the
    /// dock's edge. The theme's gap unless a theme overrides it.
    fn dock_gap(&self) -> f32 {
        self.gap()
    }

    /// The corner radius of a dock area. The theme's radius unless a
    /// theme overrides it.
    fn dock_radius(&self) -> f32 {
        self.radius()
    }

    /// The width of the border around a dock area.
    fn dock_border(&self) -> f32 {
        1.0
    }
}
