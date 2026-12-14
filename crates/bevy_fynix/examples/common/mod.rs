//! The theme the examples share.

use core::time::Duration;

use bevy::color::Color;
use bevy_fynix::tokens::{
    Curve, MotionTokens, SpacingTokens, SurfaceTokens, TextTokens,
    Tone,
};

/// The examples' theme. Nothing in the views names it: they require
/// whatever token traits they need, and this implements them.
pub struct Monokai;

fn hex(rgb: u32) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color::srgb_u8(r, g, b)
}

impl TextTokens for Monokai {
    fn tone(&self, tone: Tone) -> Color {
        match tone {
            Tone::Body => hex(0xFCFCFA),
            Tone::Dim => hex(0x939293),
            Tone::Faint => hex(0x727072),
            Tone::Accent => hex(0xFFD866),
            Tone::OnAccent => hex(0x2D2A2E),
            Tone::Critical => hex(0xFF6188),
            Tone::Success | Tone::SuccessText => hex(0xA9DC76),
            Tone::Merged | Tone::MergedText => hex(0xAB9DF2),
            Tone::Warning | Tone::WarningText => hex(0xFFD866),
            Tone::Info => hex(0x78DCE8),
            Tone::Attention => hex(0xFC9867),
            Tone::Reference => hex(0x78DCE8),
            Tone::Neutral => hex(0x939293),
            Tone::OnSolid => hex(0x2D2A2E),
        }
    }

    fn body_size(&self) -> f32 {
        14.0
    }

    fn small_size(&self) -> f32 {
        11.0
    }
}

impl SurfaceTokens for Monokai {
    fn fill(&self) -> Color {
        hex(0x403E41)
    }

    fn hover(&self) -> Color {
        hex(0x5B595C)
    }

    fn panel(&self) -> Color {
        hex(0x221F22)
    }

    // Not the hover fill, which a field is drawn in under the
    // pointer.
    fn selection(&self) -> Color {
        hex(0x7A6A2E)
    }

    fn accent(&self) -> Color {
        hex(0xFFD866)
    }
}

impl SpacingTokens for Monokai {
    fn gap(&self) -> f32 {
        8.0
    }

    fn row_height(&self) -> f32 {
        24.0
    }

    fn radius(&self) -> f32 {
        4.0
    }
}

/// A curve `millis` long that eases out: fast at the start, slow at
/// the end.
fn eased_out(millis: u64) -> Curve {
    Curve {
        duration: Duration::from_millis(millis),
        ease: |t| 1.0 - (1.0 - t) * (1.0 - t),
    }
}

impl MotionTokens for Monokai {
    fn interact(&self) -> Curve {
        eased_out(180)
    }

    fn expand(&self) -> Curve {
        eased_out(280)
    }
}
