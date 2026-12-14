use std::sync::Arc;

use bevy::asset::{AssetId, Handle};
use bevy::color::Color;
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::{Component, Mutable};
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::resource::Resource;
use bevy::ecs::world::{EntityWorldMut, World};
use bevy::platform::collections::HashMap;
use bevy::text::{
    Font, FontSize, FontSource, FontStyle, FontWeight, InlineBox,
    LineHeight, Strikethrough, StrikethroughColor,
    TextBackgroundColor, TextColor, TextFont, TextLayout, TextSpan,
    Underline, UnderlineColor,
};
use bevy::ui::widget::Text;
use fynix::{Patch, element};

use super::atom::{Atom, AtomBox, AtomHost};
use super::frame::{Frame, FrameProps};
use super::label::PatchWrap;
use super::overlay::DrawnLayout;
use crate::patch::{
    Paint, PatchForeground, PatchOpacity, PatchScale,
};
use crate::prop::Prop;
use crate::state::own_when;
use crate::tokens::{SpacingTokens, TextTokens, Tone};
use crate::transition::{blend_color, blend_f32};
use crate::visual::with_opacity;
use crate::{Bevy, Cx, Styled, View};

/// Text in more than one style: a [`Text`] with a [`TextSpan`] under
/// it for each span. A new list of spans rewrites only the spans that
/// differ.
///
/// A span can be an [`Atom`], which occupies its place in the line as
/// a view. Only [`atoms`](Rich::atoms) builds those views.
#[element(backend = Bevy, theme = TextTokens, prepare = prepare)]
pub struct Rich {
    /// The font of a span with none of its own. Bevy's default font
    /// when unset.
    #[elem(patch = PatchSpanFont)]
    pub font: Prop<FontSource>,
    /// The size of a span with none of its own. The theme's body
    /// size when unset.
    #[elem(
        default = theme.body_size(),
        patch = PatchSpanSize,
        blend = blend_f32
    )]
    pub size: Prop<f32>,
    /// The colour of a span with none of its own, by role. Body when
    /// unset.
    #[elem(
        shown = Color,
        with = |tone, theme| theme.tone(tone),
        patch = PatchSpanColor,
        blend = blend_color
    )]
    pub tone: Prop<Tone>,
    /// Whether it breaks onto more lines. It does when unset.
    #[elem(default = true, patch = PatchWrap)]
    pub wrap: Prop<bool>,
    /// How opaque every span is, 1.0 when unset.
    #[elem(default = 1.0, patch = PatchSpanOpacity, blend = blend_f32)]
    pub opacity: Prop<f32>,
    /// The factor it is scaled by around its centre after layout,
    /// 1.0 when unset.
    #[elem(default = 1.0, patch = PatchScale, blend = blend_f32)]
    pub scale: Prop<f32>,
    #[elem(patch = PatchSpans)]
    pub spans: Prop<Spans>,
}

/// Text made of `spans`, each in its own style.
pub fn rich(spans: impl Into<Prop<Vec<Span>>>) -> Rich {
    Rich {
        spans: spans.into().map(Spans::from),
        ..Rich::unset()
    }
}

own_when!(Rich);

impl Rich {
    /// This text in a box that also contains the views of its
    /// [atoms](Span::atom), so they occupy their places in the lines.
    pub fn atoms(self) -> RichAtoms {
        RichAtoms {
            frame: Frame::unset(),
            rich: self,
        }
    }
}

/// A [`Rich`] and the views of its atoms. The box has the text at its
/// origin, and no padding.
pub struct RichAtoms {
    pub frame: Frame,
    rich: Rich,
}

impl FrameProps for RichAtoms {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

impl<T> View<Bevy, T> for RichAtoms
where
    T: TextTokens + SpacingTokens + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let body = cx.build(self.frame);
        let text = cx.under(body, |cx| cx.build(self.rich));
        cx.world
            .entity_mut(text)
            .insert((AtomHost(body), DrawnLayout::default()));
        body
    }
}

/// A run of text in a [`Rich`], and how it differs from the text
/// around it, or an [`Atom`] between two runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
    /// The atom this span stands for, when it is one. Its text and
    /// look are not used.
    pub atom: Option<Atom>,
}

/// How a [`Span`] is drawn. Each `None` inherits the [`Rich`]'s
/// value, or Bevy's default where it sets none.
///
/// Colours are raw rather than a [`Tone`], for colours the theme has
/// no role for, such as syntax colours.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpanStyle {
    /// The rich text's tone when `None`.
    pub color: Option<Color>,
    /// The rich text's font when `None`.
    pub font: Option<FontSource>,
    /// The rich text's size when `None`.
    pub size: Option<f32>,
    pub weight: Option<FontWeight>,
    pub style: Option<FontStyle>,
    /// A fill behind the span, the height of its line.
    pub background: Option<Color>,
    pub underline: Option<LineColor>,
    pub strikethrough: Option<LineColor>,
}

/// The colour of a line drawn under or through a span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineColor {
    /// The span's text colour.
    Text,
    Custom(Color),
}

impl Span {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle::default(),
            atom: None,
        }
    }

    /// `atom` in the line, where it occupies the space of its view.
    pub fn atom(atom: Atom) -> Self {
        Self {
            atom: Some(atom),
            ..Self::default()
        }
    }

    pub fn color(mut self, color: Color) -> Self {
        self.style.color = Some(color);
        self
    }

    pub fn font(mut self, font: impl Into<FontSource>) -> Self {
        self.style.font = Some(font.into());
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.style.size = Some(size);
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.style.weight = Some(weight);
        self
    }

    pub fn bold(self) -> Self {
        self.weight(FontWeight::BOLD)
    }

    pub fn style(mut self, style: FontStyle) -> Self {
        self.style.style = Some(style);
        self
    }

    pub fn italic(self) -> Self {
        self.style(FontStyle::Italic)
    }

    pub fn background(mut self, color: Color) -> Self {
        self.style.background = Some(color);
        self
    }

    pub fn underline(mut self, color: LineColor) -> Self {
        self.style.underline = Some(color);
        self
    }

    pub fn strikethrough(mut self, color: LineColor) -> Self {
        self.style.strikethrough = Some(color);
        self
    }
}

/// The spans of a [`Rich`]. A clone shares the list, so a list stored
/// and passed back unchanged compares equal without being traversed.
#[derive(Clone, Debug, Default)]
pub struct Spans(Arc<[Span]>);

impl From<Vec<Span>> for Spans {
    fn from(spans: Vec<Span>) -> Self {
        Self(spans.into())
    }
}

impl PartialEq for Spans {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

#[derive(Component, Clone, Default)]
struct SpanDefaults {
    font: FontSource,
    size: f32,
}

#[derive(Component)]
struct AppliedStyle(SpanStyle);

fn prepare(world: &mut World, node: Entity) {
    world.entity_mut(node).insert((
        Text::default(),
        TextFont::default(),
        TextColor::default(),
        TextLayout::default(),
        Paint::default(),
        SpanDefaults::default(),
    ));
}

fn spans_of(world: &World, root: Entity) -> Vec<Entity> {
    world
        .get::<Children>(root)
        .into_iter()
        .flatten()
        .copied()
        .filter(|&child| {
            world.get::<AppliedStyle>(child).is_some()
                || world.get::<AtomBox>(child).is_some()
        })
        .collect()
}

/// Whether `child` can show `span` as it is, or by rewriting.
fn can_reuse(world: &World, child: Entity, span: &Span) -> bool {
    match (&span.atom, world.get::<AtomBox>(child)) {
        (Some(atom), Some(held)) => held.atom == *atom,
        (None, None) => true,
        _ => false,
    }
}

fn insert_or_update<
    C: Component<Mutability = Mutable> + PartialEq,
>(
    entity: &mut EntityWorldMut,
    value: C,
) {
    match entity.get_mut::<C>() {
        Some(mut current) => {
            current.set_if_neq(value);
        }
        None => {
            entity.insert(value);
        }
    }
}

fn insert_or_remove<
    C: Component<Mutability = Mutable> + PartialEq,
>(
    entity: &mut EntityWorldMut,
    value: Option<C>,
) {
    match value {
        Some(value) => insert_or_update(entity, value),
        None => {
            entity.remove::<C>();
        }
    }
}

fn set_marker<C: Component + Default>(
    entity: &mut EntityWorldMut,
    on: bool,
) {
    if on != entity.contains::<C>() {
        if on {
            entity.insert(C::default());
        } else {
            entity.remove::<C>();
        }
    }
}

/// The italic face of each font whose italic is a file of its own,
/// such as Inter's. Bevy draws only the faces a font's file contains
/// and slants none, so text in a font missing here is drawn upright
/// whatever italic style is requested.
#[derive(Resource, Default)]
pub struct ItalicFaces(pub HashMap<AssetId<Font>, Handle<Font>>);

impl ItalicFaces {
    /// The face of `font` to draw in `style`: its italic, when it is
    /// requested and there is one.
    pub fn face(
        &self,
        font: FontSource,
        style: FontStyle,
    ) -> FontSource {
        match &font {
            FontSource::Handle(upright)
                if style == FontStyle::Italic =>
            {
                self.0
                    .get(&upright.id())
                    .cloned()
                    .map_or(font, FontSource::Handle)
            }
            _ => font,
        }
    }
}

/// How high a line of text `size` big is, in logical pixels: Bevy's
/// own height for it, to a whole pixel. Lines a fraction of a pixel
/// high round to rows one pixel apart, so a view of a few of them
/// would change height by a pixel as it scrolled.
pub(crate) fn rounded_line_height(size: f32) -> f32 {
    (size * 1.2).round()
}

fn line_height(size: f32) -> LineHeight {
    LineHeight::Px(rounded_line_height(size))
}

fn apply_style(
    entity: &mut EntityWorldMut,
    look: &SpanStyle,
    defaults: &SpanDefaults,
    paint: Paint,
) {
    let fade = |color| with_opacity(color, paint.opacity);
    let font =
        look.font.clone().unwrap_or_else(|| defaults.font.clone());
    let style = look.style.unwrap_or_default();
    let font = match entity.world().get_resource::<ItalicFaces>() {
        Some(faces) => faces.face(font, style),
        None => font,
    };
    let size = look.size.unwrap_or(defaults.size);
    // Text too small to read, such as a hidden mark, keeps the line
    // as high as the text around it: the layout assigns text beside
    // it, a line break among it, its line height, and a line of
    // breaks alone would have none.
    let line = if size < 1.0 { defaults.size } else { size };
    insert_or_update(entity, line_height(line));
    insert_or_update(
        entity,
        TextFont {
            font,
            font_size: FontSize::Px(size),
            weight: look.weight.unwrap_or(FontWeight::NORMAL),
            style,
            ..TextFont::default()
        },
    );
    insert_or_update(
        entity,
        TextColor(fade(look.color.unwrap_or(paint.foreground))),
    );
    match look.background {
        Some(color) => {
            insert_or_update(entity, TextBackgroundColor(fade(color)))
        }
        // Bevy redraws a span when its background changes but not
        // when it is removed, so the colour is marked changed.
        None => {
            if entity.take::<TextBackgroundColor>().is_some()
                && let Some(mut ink) = entity.get_mut::<TextColor>()
            {
                ink.set_changed();
            }
        }
    }
    let line_color = |line: Option<LineColor>| match line {
        Some(LineColor::Custom(color)) => Some(fade(color)),
        Some(LineColor::Text) | None => None,
    };
    set_marker::<Underline>(entity, look.underline.is_some());
    insert_or_remove(
        entity,
        line_color(look.underline).map(UnderlineColor),
    );
    set_marker::<Strikethrough>(entity, look.strikethrough.is_some());
    insert_or_remove(
        entity,
        line_color(look.strikethrough).map(StrikethroughColor),
    );
}

fn inherited(
    world: &World,
    root: Entity,
) -> Option<(SpanDefaults, Paint)> {
    Some((
        world.get::<SpanDefaults>(root)?.clone(),
        *world.get::<Paint>(root)?,
    ))
}

pub struct PatchSpans;

impl Patch<Bevy, Spans> for PatchSpans {
    fn patch(world: &mut World, node: Entity, spans: &Spans) {
        let Some((defaults, paint)) = inherited(world, node) else {
            return;
        };
        // An empty list keeps one empty span: a text that loses its
        // last child loses `Children` with it, and Bevy lays a text
        // out again when `Children` changes but not when it is
        // removed, so its old glyphs would stay.
        let empty = [Span::default()];
        let spans = if spans.0.is_empty() {
            &empty[..]
        } else {
            &spans.0[..]
        };
        let existing = spans_of(world, node);
        // A child that cannot show its span is despawned with every
        // child after it, so the children spawned in their place stay
        // in order.
        let mut reusable = existing.len();
        for (index, span) in spans.iter().enumerate() {
            if index < reusable
                && !can_reuse(world, existing[index], span)
            {
                for &child in &existing[index..reusable] {
                    world.entity_mut(child).despawn();
                }
                reusable = index;
            }
            if let Some(atom) = &span.atom {
                if index >= reusable {
                    world.spawn((
                        InlineBox::default(),
                        AtomBox::new(atom.clone()),
                        ChildOf(node),
                    ));
                }
            } else if index < reusable {
                let mut child = world.entity_mut(existing[index]);
                if let Some(mut text) = child.get_mut::<TextSpan>()
                    && text.0 != span.text
                {
                    text.0.clone_from(&span.text);
                }
                if let Some(mut drawn) =
                    child.get_mut::<AppliedStyle>()
                    && drawn.0 != span.style
                {
                    drawn.0.clone_from(&span.style);
                    apply_style(
                        &mut child,
                        &span.style,
                        &defaults,
                        paint,
                    );
                }
            } else {
                let mut child = world.spawn((
                    TextSpan(span.text.clone()),
                    AppliedStyle(span.style.clone()),
                    ChildOf(node),
                ));
                apply_style(
                    &mut child,
                    &span.style,
                    &defaults,
                    paint,
                );
            }
        }
        for &child in
            existing.get(spans.len()..reusable).unwrap_or_default()
        {
            world.entity_mut(child).despawn();
        }
    }
}

fn reapply_styles(world: &mut World, root: Entity) {
    let Some((defaults, paint)) = inherited(world, root) else {
        return;
    };
    for child in spans_of(world, root) {
        let mut child = world.entity_mut(child);
        if let Some(look) =
            child.get::<AppliedStyle>().map(|drawn| drawn.0.clone())
        {
            apply_style(&mut child, &look, &defaults, paint);
        }
    }
}

fn set_defaults(
    world: &mut World,
    root: Entity,
    edit: impl FnOnce(&mut SpanDefaults),
) {
    let Some(mut defaults) = world.get_mut::<SpanDefaults>(root)
    else {
        return;
    };
    edit(&mut defaults);
    let defaults = defaults.clone();
    if let Some(mut font) = world.get_mut::<TextFont>(root) {
        font.font = defaults.font;
        font.font_size = FontSize::Px(defaults.size);
    }
    insert_or_update(
        &mut world.entity_mut(root),
        line_height(defaults.size),
    );
    reapply_styles(world, root);
}

pub struct PatchSpanColor;

impl Patch<Bevy, Color> for PatchSpanColor {
    fn patch(world: &mut World, node: Entity, ink: &Color) {
        PatchForeground::patch(world, node, ink);
        reapply_styles(world, node);
    }
}

pub struct PatchSpanOpacity;

impl Patch<Bevy, f32> for PatchSpanOpacity {
    fn patch(world: &mut World, node: Entity, opacity: &f32) {
        PatchOpacity::patch(world, node, opacity);
        reapply_styles(world, node);
    }
}

pub struct PatchSpanFont;

impl Patch<Bevy, FontSource> for PatchSpanFont {
    fn patch(world: &mut World, node: Entity, font: &FontSource) {
        set_defaults(world, node, |defaults| {
            defaults.font.clone_from(font);
        });
    }
}

pub struct PatchSpanSize;

impl Patch<Bevy, f32> for PatchSpanSize {
    fn patch(world: &mut World, node: Entity, size: &f32) {
        set_defaults(world, node, |defaults| defaults.size = *size);
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::color::Alpha;
    use bevy::ecs::change_detection::Tick;
    use bevy::ecs::resource::Resource;

    use super::*;
    use crate::tests::{Plain, app, children};
    use crate::tokens::MotionTokens;
    use crate::{ScopedExt, StateExt, hidden, mount, resource};

    #[derive(Resource)]
    struct Line(Vec<Span>);

    fn words(count: usize) -> Vec<Span> {
        (0..count)
            .map(|index| Span::new(format!("w{index} ")))
            .collect()
    }

    fn line(app: &mut App, spans: Vec<Span>) -> Entity {
        app.insert_resource(Line(spans));
        mount::<Plain>(
            app.world_mut(),
            rich(resource::<Line, _>(|line| line.0.clone())),
        )
    }

    fn set_line(app: &mut App, spans: Vec<Span>) {
        app.world_mut().resource_mut::<Line>().0 = spans;
        app.update();
    }

    fn text(app: &App, span: Entity) -> &str {
        &app.world().get::<TextSpan>(span).expect("a span").0
    }

    fn color(app: &App, span: Entity) -> Color {
        app.world().get::<TextColor>(span).expect("a span").0
    }

    fn changed<C: Component>(app: &App, span: Entity) -> Tick {
        app.world()
            .entity(span)
            .get_change_ticks::<C>()
            .expect("the component")
            .changed
    }

    fn ticks(app: &App, span: Entity) -> [Tick; 3] {
        [
            changed::<TextSpan>(app, span),
            changed::<TextFont>(app, span),
            changed::<TextColor>(app, span),
        ]
    }

    #[test]
    fn editing_one_span_changes_only_its_components() {
        let mut app = app();
        let root = line(&mut app, words(4));
        let spans = children(&app, root);
        let before = spans
            .iter()
            .map(|&span| ticks(&app, span))
            .collect::<Vec<_>>();

        let mut edited = words(4);
        edited[2] =
            Span::new("two ").color(Color::srgb(1.0, 0.0, 0.0));
        set_line(&mut app, edited);

        assert_eq!(children(&app, root), spans, "no span respawned");
        for (index, &span) in spans.iter().enumerate() {
            let after = ticks(&app, span);
            if index == 2 {
                assert_ne!(
                    after[0], before[2][0],
                    "the text changed"
                );
                assert_eq!(
                    after[1], before[2][1],
                    "the font did not"
                );
                assert_ne!(
                    after[2], before[2][2],
                    "the colour changed"
                );
            } else {
                assert_eq!(
                    after, before[index],
                    "span {index} untouched"
                );
            }
        }
        assert_eq!(text(&app, spans[2]), "two ");
        assert_eq!(color(&app, spans[2]), Color::srgb(1.0, 0.0, 0.0));
    }

    #[test]
    fn spans_are_spawned_and_despawned_only_at_the_end() {
        let mut app = app();
        let root = line(&mut app, words(3));
        let first = children(&app, root);

        set_line(&mut app, words(5));
        let grown = children(&app, root);
        assert_eq!(grown.len(), 5);
        assert_eq!(grown[..3], first[..], "the first 3 kept");
        assert_eq!(text(&app, grown[4]), "w4 ");

        set_line(&mut app, Vec::new());
        assert_eq!(
            children(&app, root),
            [first[0]],
            "one empty span kept"
        );
        assert_eq!(text(&app, first[0]), "");
        for &despawned in &grown[1..] {
            assert!(
                app.world().get_entity(despawned).is_err(),
                "despawned"
            );
        }

        set_line(&mut app, words(2));
        assert_eq!(children(&app, root)[0], first[0]);
        assert_eq!(text(&app, children(&app, root)[1]), "w1 ");
    }

    fn chip(key: &str) -> Atom {
        Atom::new::<Plain>(key, key, || unreachable!("not built"))
    }

    #[test]
    fn an_atom_is_an_inline_box_and_a_changed_one_keeps_the_order() {
        let mut app = app();
        let spans = |atom| {
            vec![Span::new("x "), Span::atom(atom), Span::new(" y")]
        };
        let root = line(&mut app, spans(chip("a")));
        let before = children(&app, root);
        let is_box = |app: &App, kid| {
            app.world().get::<InlineBox>(kid).is_some()
        };
        assert_eq!(before.len(), 3);
        assert!(!is_box(&app, before[0]));
        assert!(is_box(&app, before[1]));

        set_line(&mut app, spans(chip("b")));

        let after = children(&app, root);
        assert_eq!(after.len(), 3);
        assert_eq!(after[0], before[0], "the span before it is kept");
        assert!(is_box(&app, after[1]));
        assert_ne!(after[1], before[1], "a new atom, a new box");
        assert_eq!(text(&app, after[2]), " y");
        assert!(app.world().get_entity(before[1]).is_err());
    }

    #[test]
    fn a_span_loses_what_its_look_no_longer_has() {
        let mut app = app();
        let styled = Span::new("x")
            .background(Color::BLACK)
            .underline(LineColor::Custom(Color::WHITE));
        let root = line(&mut app, vec![styled]);
        let span = children(&app, root)[0];
        assert!(
            app.world().get::<TextBackgroundColor>(span).is_some()
        );
        assert!(app.world().get::<UnderlineColor>(span).is_some());

        set_line(
            &mut app,
            vec![Span::new("x").underline(LineColor::Text)],
        );

        let world = app.world();
        assert!(world.get::<TextBackgroundColor>(span).is_none());
        assert!(world.get::<Underline>(span).is_some());
        assert!(world.get::<UnderlineColor>(span).is_none());
    }

    #[derive(Resource)]
    struct ToneSource(Tone);

    #[test]
    fn a_tone_transition_applies_to_every_span_without_a_colour() {
        let mut app = app();
        app.insert_resource(ToneSource(Tone::Body));
        let own = Color::srgb(0.0, 0.0, 1.0);
        let root = mount::<Plain>(
            app.world_mut(),
            rich(vec![
                Span::new("a "),
                Span::new("b ").color(own),
                Span::new("c"),
            ])
            .tone(resource::<ToneSource, _>(|shade| shade.0))
            .transition(Plain::interact),
        );
        let spans = children(&app, root);
        assert_eq!(color(&app, spans[0]), Color::WHITE);

        app.world_mut().resource_mut::<ToneSource>().0 = Tone::Accent;
        app.update();
        let orange = Color::srgb(1.0, 0.5, 0.0);
        let midway = color(&app, root);
        assert_ne!(midway, Color::WHITE, "50ms of 100ms");
        assert_ne!(midway, orange, "50ms of 100ms");
        assert_eq!(color(&app, spans[0]), midway);
        assert_eq!(color(&app, spans[2]), midway);
        assert_eq!(
            color(&app, spans[1]),
            own,
            "its own colour stays"
        );

        app.update();
        assert_eq!(color(&app, spans[0]), orange);
        assert_eq!(color(&app, spans[2]), orange);
    }

    #[test]
    fn opacity_fades_every_span_and_its_background() {
        let mut app = app();
        let own = Color::srgb(0.0, 0.0, 1.0);
        let background_color = Color::srgb(0.2, 0.2, 0.2);
        let root = mount::<Plain>(
            app.world_mut(),
            rich(vec![
                Span::new("a "),
                Span::new("b ")
                    .color(own)
                    .background(background_color),
            ])
            .opacity(0.25),
        );
        let spans = children(&app, root);

        assert_eq!(
            color(&app, spans[0]),
            Color::WHITE.with_alpha(0.25)
        );
        assert_eq!(color(&app, spans[1]), own.with_alpha(0.25));
        let background =
            app.world().get::<TextBackgroundColor>(spans[1]).unwrap();
        assert_eq!(background.0, background_color.with_alpha(0.25));

        let hidden = mount::<Plain>(
            app.world_mut(),
            rich(vec![
                Span::new("a "),
                Span::new("b")
                    .color(own)
                    .background(background_color),
            ])
            .appear::<Plain>(hidden),
        );
        let spans = children(&app, hidden);
        for &span in &spans {
            assert_eq!(
                color(&app, span).alpha(),
                0.0,
                "built unseen"
            );
        }

        app.update();
        app.update();
        assert_eq!(color(&app, spans[0]), Color::WHITE, "faded in");
        assert_eq!(color(&app, spans[1]), own, "faded in");
        let background =
            app.world().get::<TextBackgroundColor>(spans[1]).unwrap();
        assert_eq!(background.0, background_color, "faded in");
    }

    #[derive(Resource)]
    struct RootFont(f32, &'static str);

    #[test]
    fn the_root_font_and_size_apply_to_spans_with_none_of_their_own()
    {
        let mut app = app();
        app.insert_resource(RootFont(9.0, "Root"));
        let root = mount::<Plain>(
            app.world_mut(),
            rich(vec![
                Span::new("a "),
                Span::new("b")
                    .size(20.0)
                    .font(FontSource::family("Own")),
            ])
            .size(resource::<RootFont, _>(|face| face.0))
            .font(resource::<RootFont, _>(|face| {
                FontSource::family(face.1)
            })),
        );
        let spans = children(&app, root);
        let font = |span| app.world().get::<TextFont>(span).unwrap();

        assert_eq!(font(spans[0]).font_size, FontSize::Px(9.0));
        assert_eq!(font(spans[0]).font, FontSource::family("Root"));
        assert_eq!(font(spans[1]).font_size, FontSize::Px(20.0));
        assert_eq!(font(spans[1]).font, FontSource::family("Own"));

        *app.world_mut().resource_mut::<RootFont>() =
            RootFont(12.0, "Next");
        app.update();
        let font = |span| app.world().get::<TextFont>(span).unwrap();
        assert_eq!(font(spans[0]).font_size, FontSize::Px(12.0));
        assert_eq!(font(spans[0]).font, FontSource::family("Next"));
        assert_eq!(font(spans[1]).font_size, FontSize::Px(20.0));
        assert_eq!(font(spans[1]).font, FontSource::family("Own"));
    }
}
