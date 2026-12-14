//! Blending for Bevy's types, on the core's `Interpolation`.

use bevy::color::{Alpha, Color, Mix, Oklaba};
use bevy::ecs::resource::Resource;
use fynix::lenz::Lenz;
use motiongfx_interp::interpolation::Interpolation;

/// Marks the interpolations this crate adds for Bevy's types, which
/// the orphan rule prevents from using the default marker.
pub struct BevyMarker;

/// Blended in Oklab, whatever space either colour is stored in, each
/// colour weighted by its alpha. A fade to or from a clear colour
/// keeps the other's hue, as a clear colour has none to show.
impl Interpolation<BevyMarker> for Color {
    fn interp(a: &Self, b: &Self, t: f32) -> Self {
        let (a, b) = (Oklaba::from(*a), Oklaba::from(*b));
        let alpha = a.alpha + (b.alpha - a.alpha) * t;
        let mix_factor =
            if alpha > 0.0 { b.alpha * t / alpha } else { t };
        a.mix(&b, mix_factor).with_alpha(alpha).into()
    }
}

/// How two colours blend, for `#[elem(blend = ..)]`.
pub fn blend_color(from: &Color, to: &Color, t: f32) -> Color {
    <Color as Interpolation<BevyMarker>>::interp(from, to, t)
}

/// How two numbers blend, for `#[elem(blend = ..)]`.
pub fn blend_f32(from: &f32, to: &f32, t: f32) -> f32 {
    <f32 as Interpolation<()>>::interp(from, to, t)
}

/// When set, every transition finishes at once.
#[derive(Resource, Lenz, Default, Clone, Copy, Debug)]
#[lenz(crate = fynix::lenz)]
pub struct ReducedMotion(pub bool);

#[cfg(test)]
mod tests {
    use bevy::color::ColorToComponents;

    use super::*;

    #[test]
    fn a_colour_fading_from_transparent_keeps_its_hue() {
        let cream = Color::srgb(0.9, 0.8, 0.6);

        let half = blend_color(&Color::NONE, &cream, 0.5);

        let diff = half.to_srgba().to_vec4()
            - cream.with_alpha(0.5).to_srgba().to_vec4();
        assert!(diff.abs().max_element() < 1e-4, "{half:?}");
    }
}
