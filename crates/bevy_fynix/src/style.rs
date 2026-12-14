//! Styles: rule bundles written as a chain instead of by hand.
//!
//! A [`Style`] only collects what would be passed to `cx.set`,
//! `cx.root` and `cx.when`, then replays it when applied. It adds
//! nothing to what rules can do: colours are read from the theme in
//! closures, a state's look is a nested style, and a style applies
//! with [`ScopedExt::rules`](crate::ScopedExt::rules) like any bundle.
//!
//! ```ignore
//! let danger = style::<Theme>()
//!     .fill(|t| t.fill())
//!     .tone(Tone::Critical)
//!     .hovered(|s| s.fill(|t| t.hover()))
//!     .pressed(|s| s.fill(|t| t.pressed()))
//!     .transition(Theme::interact);
//!
//! button(label("Delete")).rules(danger.bundle())
//! ```
//!
//! The theme type is named once, on [`style`], as a closure cannot
//! require the token traits of a theme type that has not been
//! specified.
//!
//! Fills and frame rules apply to the root frame alone, so a button's
//! content keeps its own. Tones apply to every [`Label`], [`Rich`]
//! and [`Icon`] in the view, and element rules every element of their
//! kind, as a set rule does.
//!
//! Later steps override earlier ones, in one style and in
//! [`then`](Style::then), as later set rules do. A state's rules
//! override the resting ones while it is active, and a state written
//! later overrides an earlier one while both are active, so write
//! `pressed` after `hovered`. A style that sets `hovered` but no
//! `pressed` shows its hover look while pressed.

use bevy::color::Color;
use bevy::ecs::component::Component;

use crate::state::{Hovered, Pressed, State};
use crate::tokens::{Curve, Tone};
use crate::views::{Frame, Icon, Label, Rich};
use crate::{Bevy, Cx};

type Step<T> = Box<dyn FnOnce(&mut Cx<'_, Bevy, T>) + Send + Sync>;

/// A chain of rules for a view built under the theme `T`, applied
/// with [`bundle`](Self::bundle).
#[must_use]
pub struct Style<T> {
    steps: Vec<Step<T>>,
}

/// An empty style under the theme `T`.
pub fn style<T: 'static>() -> Style<T> {
    Style { steps: Vec::new() }
}

impl<T: 'static> Default for Style<T> {
    fn default() -> Self {
        style()
    }
}

impl<T: 'static> Style<T> {
    fn step(
        mut self,
        step: impl FnOnce(&mut Cx<'_, Bevy, T>) + Send + Sync + 'static,
    ) -> Self {
        self.steps.push(Box::new(step));
        self
    }

    /// This, with the root frame restyled by `rule`.
    pub fn frame(
        self,
        rule: impl Fn(Frame, &T) -> Frame + Send + Sync + 'static,
    ) -> Self {
        self.step(|cx| cx.root(|cx| cx.set::<Frame>(rule)))
    }

    /// This, with the root frame filled with the colour `colour`
    /// reads from the theme.
    pub fn fill(
        self,
        colour: impl Fn(&T) -> Color + Send + Sync + 'static,
    ) -> Self {
        self.frame(move |frame, theme| frame.fill(colour(theme)))
    }

    /// This, with every [`Label`] restyled by `rule`.
    pub fn label(
        self,
        rule: impl Fn(Label, &T) -> Label + Send + Sync + 'static,
    ) -> Self {
        self.step(|cx| cx.set::<Label>(rule))
    }

    /// This, with every [`Icon`] restyled by `rule`.
    pub fn icon(
        self,
        rule: impl Fn(Icon, &T) -> Icon + Send + Sync + 'static,
    ) -> Self {
        self.step(|cx| cx.set::<Icon>(rule))
    }

    /// This, with every [`Label`], [`Rich`] and [`Icon`] drawn in
    /// `tone`.
    pub fn tone(self, tone: Tone) -> Self {
        self.label(move |label, _| label.tone(tone))
            .icon(move |icon, _| icon.tone(tone))
            .step(move |cx| {
                cx.set::<Rich>(move |rich, _| rich.tone(tone))
            })
    }

    /// This, with the style `state_style` returns from an empty one
    /// applying while the root node has the component `S`.
    pub fn when<S: Component>(
        self,
        state_style: impl FnOnce(Self) -> Self,
    ) -> Self {
        let inner = state_style(style());
        self.step(|cx| {
            cx.when::<State<S>>(|cx| inner.apply(cx));
        })
    }

    /// This, with `hover_style` applying while the pointer is over
    /// the view.
    pub fn hovered(
        self,
        hover_style: impl FnOnce(Self) -> Self,
    ) -> Self {
        self.when::<Hovered>(hover_style)
    }

    /// This, with `press_style` applying while a pointer button is
    /// down on the view. Write it after [`hovered`](Self::hovered).
    pub fn pressed(
        self,
        press_style: impl FnOnce(Self) -> Self,
    ) -> Self {
        self.when::<Pressed>(press_style)
    }

    /// This, with every element in the view animating to new values
    /// over the curve `curve` reads from the theme, such as
    /// `T::interact`.
    pub fn transition(self, curve: fn(&T) -> Curve) -> Self {
        self.step(move |cx| cx.transition(curve))
    }

    /// This, running the bundle `bundle`, such as
    /// [`ghost`](crate::views::ghost), as the next step. A hovered
    /// look written after it shows while pressed too, unless a
    /// pressed look is written as well.
    pub fn with(
        self,
        bundle: impl FnOnce(&mut Cx<'_, Bevy, T>) + Send + Sync + 'static,
    ) -> Self {
        self.step(bundle)
    }

    /// This, then `next`, which overrides it where both set a value.
    pub fn then(mut self, next: Self) -> Self {
        self.steps.extend(next.steps);
        self
    }

    /// Sets the rules of this style in `cx`.
    pub fn apply(self, cx: &mut Cx<'_, Bevy, T>) {
        for step in self.steps {
            step(cx);
        }
    }

    /// This, as a bundle for [`ScopedExt::rules`].
    ///
    /// [`ScopedExt::rules`]: crate::ScopedExt::rules
    pub fn bundle(
        self,
    ) -> impl FnOnce(&mut Cx<'_, Bevy, T>) + Send + Sync + 'static
    {
        move |cx: &mut Cx<'_, Bevy, T>| self.apply(cx)
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::entity::Entity;
    use bevy::text::TextColor;
    use bevy::ui::BackgroundColor;

    use super::*;
    use crate::tests::{self, Plain};
    use crate::tokens::{MotionTokens, SurfaceTokens, TextTokens};
    use crate::views::{button, ghost, label, row};
    use crate::{ScopedExt, mount};

    const REST: Color = Color::srgb(0.2, 0.2, 0.2);
    const RED: Color = Color::srgb(1.0, 0.0, 0.0);
    const GREEN: Color = Color::srgb(0.0, 1.0, 0.0);
    const BLUE: Color = Color::srgb(0.0, 0.0, 1.0);

    fn fill(app: &App, node: Entity) -> Color {
        app.world().get::<BackgroundColor>(node).unwrap().0
    }

    fn text_color(app: &App, node: Entity) -> Color {
        let text = tests::children(app, node)[0];
        app.world().get::<TextColor>(text).unwrap().0
    }

    /// Sets whether the pointer is over `node` and a button is
    /// pressed on it, as `hovered` and `pressed` specify, and runs
    /// the transitions to completion.
    fn set_pointer_state(
        app: &mut App,
        node: Entity,
        hovered: bool,
        pressed: bool,
    ) {
        tests::hover(app, node, hovered);
        tests::press(app, node, pressed);
        app.update();
        app.update();
    }

    fn custom() -> Style<Plain> {
        style::<Plain>()
            .fill(|theme| theme.fill())
            .hovered(|s| s.fill(|_| GREEN))
            .pressed(|s| s.fill(|_| BLUE).tone(Tone::Accent))
            .transition(Plain::interact)
    }

    #[test]
    fn a_style_has_a_look_for_hover_and_a_look_for_press() {
        let mut app = tests::app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).rules(custom().bundle()),
        );

        set_pointer_state(&mut app, node, true, false);
        assert_eq!(fill(&app, node), GREEN);
        assert_eq!(text_color(&app, node), Color::WHITE);

        set_pointer_state(&mut app, node, true, true);
        assert_eq!(fill(&app, node), BLUE, "pressed beats hovered");
        assert_eq!(
            text_color(&app, node),
            Plain::default().tone(Tone::Accent)
        );

        set_pointer_state(&mut app, node, true, false);
        assert_eq!(fill(&app, node), GREEN);
        set_pointer_state(&mut app, node, false, false);
        assert_eq!(fill(&app, node), REST);
    }

    #[test]
    fn a_style_applies_to_the_root_frame_and_not_the_content() {
        let mut app = tests::app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(row((label("x"),)))
                .rules(style::<Plain>().fill(|_| RED).bundle()),
        );
        let content = tests::children(&app, node)[0];

        assert_eq!(fill(&app, node), RED);
        assert_eq!(fill(&app, content), Color::NONE);
    }

    #[test]
    fn a_style_tones_the_labels_in_the_view() {
        let mut app = tests::app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(row((label("x"),))).rules(
                style::<Plain>()
                    .tone(Tone::Dim)
                    .hovered(|s| s.tone(Tone::Accent))
                    .bundle(),
            ),
        );
        let row = tests::children(&app, node)[0];
        let text = tests::children(&app, row)[0];
        let colour =
            |app: &App| app.world().get::<TextColor>(text).unwrap().0;
        assert_eq!(colour(&app), Plain::default().tone(Tone::Dim));

        set_pointer_state(&mut app, node, true, false);
        assert_eq!(colour(&app), Plain::default().tone(Tone::Accent));
    }

    #[test]
    fn then_lets_the_next_style_override() {
        let mut app = tests::app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).rules(
                style::<Plain>()
                    .fill(|_| RED)
                    .hovered(|s| s.fill(|_| RED))
                    .then(
                        style()
                            .fill(|_| GREEN)
                            .hovered(|s| s.fill(|_| BLUE)),
                    )
                    .bundle(),
            ),
        );
        assert_eq!(fill(&app, node), GREEN);

        set_pointer_state(&mut app, node, true, false);
        assert_eq!(fill(&app, node), BLUE);
    }

    #[test]
    fn a_hover_look_added_to_a_bundle_shows_while_pressed_too() {
        let mut app = tests::app();
        let node = mount::<Plain>(
            app.world_mut(),
            button(label("x")).rules(
                style::<Plain>()
                    .with(ghost)
                    .hovered(|s| s.fill(|_| GREEN))
                    .bundle(),
            ),
        );

        set_pointer_state(&mut app, node, true, true);

        assert_eq!(
            fill(&app, node),
            GREEN,
            "written later than ghost's"
        );
    }
}
