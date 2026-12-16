//! The editable text node inside a [`TextField`](super::TextField)
//! or a [`NumberField`](super::NumberField).
//!
//! It needs Bevy's `TextInputPlugin` for the keys and the
//! pointer, which `DefaultPlugins` adds.

use bevy::color::Color;
use bevy::ecs::change_detection::Mut;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::query::Changed;
use bevy::ecs::system::{Commands, Query, Res};
use bevy::ecs::world::World;
use bevy::input::ButtonInput;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{
    FocusCause, FocusGained, FocusLost, FocusedInput, InputFocus,
};
use bevy::text::{
    EditableText, FontCx, LayoutCx, LineBreak, TextEdit, TextLayout,
};
use bevy::time::{Real, Time};
use bevy::ui::{Node, px};
use bevy::window::SystemCursorIcon;
use fynix::element;

use super::history::{self, Change, Direction, History};
use super::label::PatchTextSize;
use crate::Bevy;
use crate::cursor::EntityCursor;
use crate::patch::{
    Paint, PatchForeground, PatchOpacity, PatchScale, patch,
};
use crate::prop::Prop;
use crate::state::own_when;
use crate::tokens::{TextTokens, Tone};
use crate::transition::{blend_color, blend_f32};

/// A single line of editable text.
///
/// It shows `text`, or `number` inside a number field, while it is
/// not being edited, and what the user typed while it is.
#[element(backend = Bevy, theme = TextTokens, prepare = prepare)]
pub struct TextInput {
    #[elem(patch = PatchEntryText)]
    pub text: Prop<String>,
    #[elem(patch = PatchEntryNumber)]
    pub number: Prop<f64>,
    /// The theme's body size when unset.
    #[elem(
        default = theme.body_size(),
        patch = PatchTextSize,
        blend = blend_f32
    )]
    pub size: Prop<f32>,
    /// The colour, by role. Body when unset.
    #[elem(
        shown = Color,
        with = |tone, theme| theme.tone(tone),
        patch = PatchForeground,
        blend = blend_color
    )]
    pub tone: Prop<Tone>,
    /// How opaque it is, 1.0 when unset.
    #[elem(default = 1.0, patch = PatchOpacity, blend = blend_f32)]
    pub opacity: Prop<f32>,
    /// The factor it is scaled by around its centre after layout,
    /// 1.0 when unset.
    #[elem(default = 1.0, patch = PatchScale, blend = blend_f32)]
    pub scale: Prop<f32>,
}

own_when!(TextInput);

/// What an input shows when nobody is editing it, and the state of
/// an edit.
#[derive(Component, Default)]
pub(crate) struct Entry {
    pub(super) text: String,
    pub(super) number: Option<f64>,
    /// The text last written to the display.
    displayed: String,
    /// From the focus gained until the edit ends, which may be ahead
    /// of the focus leaving.
    editing: bool,
}

/// A text with the selection in it, as byte indices: where it was
/// anchored and where the caret was.
type Snapshot = (String, (usize, usize));

/// The undo history of a field, and what it last saw in it.
#[derive(Component, Default)]
pub(crate) struct Undoing {
    history: History<Snapshot>,
    last: String,
    /// The selection when the text was last seen.
    selection: (usize, usize),
    /// Whether an input method composed since the text last changed,
    /// so what it commits is no typing.
    composed: bool,
    /// Whether the last key pressed pastes or cuts, so the change
    /// it makes is no typing.
    clipped: bool,
}

/// How a number is read and written. On the node of an input that
/// holds one.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct NumberSpec {
    pub step: f64,
    pub precision: Option<usize>,
    pub min: f64,
    pub max: f64,
    /// Whether the value is whole, so it is rounded and shown with
    /// no decimals.
    pub integer: bool,
}

impl NumberSpec {
    /// `value` cleaned of float noise, rounded if whole, and clamped
    /// to the range.
    pub fn clamp(&self, value: f64) -> f64 {
        let value = round9(value);
        let value = if self.integer { value.round() } else { value };
        value.max(self.min).min(self.max) + 0.0
    }

    fn format(&self, value: f64) -> String {
        match self.precision {
            _ if self.integer => {
                format!("{:.0}", value.round() + 0.0)
            }
            Some(precision) => format!("{value:.precision$}"),
            None => round9(value).to_string(),
        }
    }
}

fn round9(value: f64) -> f64 {
    if value.abs() < 1e15 {
        (value * 1e9).round() / 1e9 + 0.0
    } else {
        value
    }
}

impl Entry {
    fn display_text(&self, spec: Option<&NumberSpec>) -> String {
        match (spec, self.number) {
            (Some(spec), Some(number)) => spec.format(number),
            _ => self.text.clone(),
        }
    }
}

/// A handler run with the whole world and a value.
type Handler<V> = Box<dyn Fn(&mut World, V) + Send + Sync>;

/// Run with the text of a text field when it is committed.
#[derive(Component)]
pub(super) struct TextCommit(pub Handler<String>);

/// Run with the value of a number field when it changes.
#[derive(Component)]
pub(super) struct NumberChange(pub Handler<f64>);

/// Runs `call` with the `C` on `node` removed from it, so `call` can
/// use the whole world.
pub(super) fn call<C: Component>(
    world: &mut World,
    node: Entity,
    call: impl FnOnce(&C, &mut World),
) {
    let Some(handler) = world
        .get_entity_mut(node)
        .ok()
        .and_then(|mut entity| entity.take::<C>())
    else {
        return;
    };
    call(&handler, world);
    if let Ok(mut entity) = world.get_entity_mut(node) {
        entity.insert(handler);
    }
}

fn prepare(world: &mut World, node: Entity) {
    if let Some(mut layout) = world.get_mut::<Node>(node) {
        layout.flex_grow = 1.0;
        layout.min_width = px(0.0);
    }
    world
        .entity_mut(node)
        .insert((
            EditableText::default(),
            // Bevy types only into a field marked as its text input.
            bevy::ui_widgets::TextInput,
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..TextLayout::default()
            },
            Paint::default(),
            Entry::default(),
            Undoing::default(),
            EntityCursor(SystemCursorIcon::Text),
            TabIndex(0),
        ))
        .observe(focus_gained)
        .observe(focus_lost)
        .observe(key);
}

patch!(PatchEntryText, String, |entity, v| {
    if let Some(mut entry) = entity.get_mut::<Entry>() {
        entry.text.clone_from(v);
    }
});
patch!(PatchEntryNumber, f64, |entity, v| {
    if let Some(mut entry) = entity.get_mut::<Entry>() {
        entry.number = Some(*v);
    }
});

fn is_focused(world: &World, node: Entity) -> bool {
    world
        .get_resource::<InputFocus>()
        .is_some_and(|focus| focus.get() == Some(node))
}

/// Whether `node` is being typed into.
pub(super) fn is_editing(world: &World, node: Entity) -> bool {
    is_focused(world, node)
        || world.get::<Entry>(node).is_some_and(|entry| entry.editing)
}

/// Writes what `node` shows when nobody is editing it into its
/// display.
pub(super) fn refresh_display(world: &mut World, node: Entity) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    let Some(entry) = entity.get::<Entry>() else {
        return;
    };
    let shown = entry.display_text(entity.get::<NumberSpec>());
    if entry.displayed != shown
        && let Some(mut entry) = entity.get_mut::<Entry>()
    {
        entry.displayed.clone_from(&shown);
    }
    if let Some(mut text) = entity.get_mut::<EditableText>()
        && text.value().to_string() != shown
    {
        text.editor_mut().set_text(&shown);
        // What is put there from outside is not an edit to undo.
        if let Some(mut undoing) = entity.get_mut::<Undoing>() {
            undoing.history.reset();
            undoing.last = shown;
            undoing.selection = (0, 0);
        }
    }
}

/// What a text change from `before` to `text` was: typing when it
/// added one character, else a step of its own.
fn change_of(before: &str, text: &str) -> Change {
    let at = before
        .chars()
        .zip(text.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    if text.chars().count() == before.chars().count() + 1
        && let Some(added) = text[at..].chars().next()
        && format!(
            "{}{}",
            &text[..at],
            &text[at + added.len_utf8()..]
        ) == before
    {
        return history::typing(&before[..at], &added.to_string())
            .unwrap_or(Change::Other);
    }
    Change::Other
}

/// The selection of `field` as the byte of its anchor and of its
/// caret.
fn selection_of(field: &EditableText) -> (usize, usize) {
    let selection = field.editor().raw_selection();
    (selection.anchor().index(), selection.focus().index())
}

/// Notes in the history of `node` what was typed since it last
/// looked, and where the selection is.
fn track(world: &mut World, node: Entity) {
    let now = world
        .get_resource::<Time<Real>>()
        .map_or(core::time::Duration::ZERO, |time| time.elapsed());
    let Some((text, selection, composing)) =
        world.get::<EditableText>(node).map(|field| {
            (
                field.value().to_string(),
                selection_of(field),
                field.is_composing(),
            )
        })
    else {
        return;
    };
    let Some(mut undoing) = world.get_mut::<Undoing>(node) else {
        return;
    };
    // What is composed is not in the text yet.
    if composing {
        undoing.composed = true;
        return;
    }
    if undoing.last == text {
        // The caret moved: the next letter starts a step.
        if undoing.selection != selection {
            undoing.selection = selection;
            undoing.history.break_run();
        }
        return;
    }
    let before = core::mem::replace(&mut undoing.last, text.clone());
    let before_selection =
        core::mem::replace(&mut undoing.selection, selection);
    let change = match undoing.composed || undoing.clipped {
        true => Change::Other,
        false => change_of(&before, &text),
    };
    undoing.composed = false;
    undoing
        .history
        .record((before, before_selection), change, now);
}

/// Has each input whose text changed note it in its history.
pub(crate) fn track_edits(
    changed: Query<Entity, Changed<EditableText>>,
    mut commands: Commands,
) {
    for node in &changed {
        commands.queue(move |world: &mut World| track(world, node));
    }
}

/// Goes back or forward one step in the text of `node`.
fn step(world: &mut World, node: Entity, way: Direction) {
    track(world, node);
    let Some(current) =
        world.get::<EditableText>(node).map(|field| {
            (field.value().to_string(), selection_of(field))
        })
    else {
        return;
    };
    let Some(mut undoing) = world.get_mut::<Undoing>(node) else {
        return;
    };
    let stepped = match way {
        Direction::Undo => undoing.history.undo(current),
        Direction::Redo => undoing.history.redo(current),
    };
    let Some((text, (anchor, caret))) = stepped else {
        return;
    };
    undoing.last.clone_from(&text);
    undoing.selection = (anchor, caret);
    world.resource_scope(|world, mut fonts: Mut<FontCx>| {
        world.resource_scope(|world, mut layouts: Mut<LayoutCx>| {
            let Some(mut field) = world.get_mut::<EditableText>(node)
            else {
                return;
            };
            field.editor_mut().set_text(&text);
            field
                .editor_mut()
                .driver(&mut fonts, &mut layouts.0)
                .select_byte_range(anchor, caret);
        });
    });
}

/// Updates the display of every input whose entry changed, except
/// the one being edited.
pub(crate) fn sync_text_inputs(
    changed: Query<Entity, Changed<Entry>>,
    mut commands: Commands,
) {
    for node in &changed {
        commands.queue(move |world: &mut World| {
            if !is_editing(world, node) {
                refresh_display(world, node);
            }
        });
    }
}

/// Focuses `node`, with the caret at the end of its text.
pub(super) fn focus(world: &mut World, node: Entity) {
    if is_focused(world, node) {
        return;
    }
    if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
        focus.set(node, FocusCause::Pressed);
    }
    if let Some(mut text) = world.get_mut::<EditableText>(node) {
        text.queue_edit(TextEdit::TextEnd(false));
    }
}

fn focus_gained(gained: On<FocusGained>, mut commands: Commands) {
    let node = gained.event_target();
    commands.queue(move |world: &mut World| {
        // A new edit starts from what is shown.
        track(world, node);
        if let Some(mut undoing) = world.get_mut::<Undoing>(node) {
            undoing.history.reset();
        }
        if let Some(mut entry) = world.get_mut::<Entry>(node) {
            entry.editing = true;
        }
    });
}

fn focus_lost(lost: On<FocusLost>, mut commands: Commands) {
    let node = lost.event_target();
    commands.queue(move |world: &mut World| {
        if world.get::<Entry>(node).is_some_and(|e| e.editing) {
            commit(world, node, false);
        }
    });
}

fn key(
    mut key: On<FocusedInput<KeyboardInput>>,
    texts: Query<&EditableText>,
    keys: Option<Res<ButtonInput<Key>>>,
    mut commands: Commands,
) {
    let node = key.focused_entity;
    let composing =
        texts.get(node).is_ok_and(EditableText::is_composing);
    if !key.input.state.is_pressed() || composing {
        return;
    }
    let mac = cfg!(target_os = "macos");
    let clips = match &key.input.logical_key {
        Key::Paste | Key::Cut => true,
        Key::Character(typed) => {
            let held = |held: Key| {
                keys.as_ref().is_some_and(|keys| keys.pressed(held))
            };
            held(if mac { Key::Super } else { Key::Control })
                && ["v", "x"]
                    .iter()
                    .any(|letter| typed.eq_ignore_ascii_case(letter))
        }
        _ => false,
    };
    commands.queue(move |world: &mut World| {
        if let Some(mut undoing) = world.get_mut::<Undoing>(node) {
            undoing.clipped = clips;
        }
    });
    let (command, other) = match mac {
        true => (Key::Super, Key::Control),
        false => (Key::Control, Key::Super),
    };
    let down = |held: Key| {
        keys.as_ref().is_some_and(|keys| keys.pressed(held))
    };
    let only_command =
        down(command) && !down(other) && !down(Key::Alt);
    if let Some(way) = history::direction(
        &key.input,
        only_command,
        down(Key::Shift),
        mac,
    ) {
        key.propagate(false);
        commands
            .queue(move |world: &mut World| step(world, node, way));
        return;
    }
    let enter = match key.input.logical_key {
        Key::Enter => true,
        Key::Escape => false,
        _ => return,
    };
    commands.queue(move |world: &mut World| {
        if enter {
            commit(world, node, true);
        } else {
            refresh_display(world, node);
        }
        if let Some(mut entry) = world.get_mut::<Entry>(node) {
            entry.editing = false;
        }
        if let Some(mut focus) =
            world.get_resource_mut::<InputFocus>()
            && focus.get() == Some(node)
        {
            focus.clear();
        }
    });
}

/// Passes what was typed in `node` to its handler, if it differs from
/// what was shown (or `always`, for text), and displays the resulting
/// value.
fn commit(world: &mut World, node: Entity, always: bool) {
    let Some(typed) = world
        .get::<EditableText>(node)
        .map(|text| text.value().to_string())
    else {
        return;
    };
    let Some(entry) = world.get::<Entry>(node) else {
        return;
    };
    let unchanged = typed == entry.displayed;
    match world.get::<NumberSpec>(node).copied() {
        None if always || !unchanged => {
            if let Some(mut entry) = world.get_mut::<Entry>(node) {
                entry.text.clone_from(&typed);
            }
            call::<TextCommit>(world, node, |commit, world| {
                (commit.0)(world, typed);
            });
        }
        Some(spec) if !unchanged => {
            let parsed = typed.trim().parse::<f64>().ok();
            if let Some(value) = parsed.filter(|v| v.is_finite()) {
                let value = spec.clamp(value);
                call::<NumberChange>(world, node, |change, world| {
                    (change.0)(world, value);
                });
            }
        }
        _ => {}
    }
    if let Some(mut entry) = world.get_mut::<Entry>(node) {
        entry.editing = false;
    }
    refresh_display(world, node);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_change_is_typing_only_when_it_adds_one_character() {
        let typing = |starts_word| Change::Typing { starts_word };
        assert_eq!(change_of("", "a"), typing(true));
        assert_eq!(change_of("a", "ab"), typing(false));
        assert_eq!(change_of("a b", "a bc"), typing(false));
        assert_eq!(change_of("a ", "a b"), typing(true));
        assert_eq!(change_of("ac", "abc"), typing(false));
        assert_eq!(change_of("ab", "a"), Change::Other);
        assert_eq!(change_of("abc", "xyz"), Change::Other);
        assert_eq!(change_of("a", "abc"), Change::Other);
    }

    const INTER: &[u8] =
        include_bytes!("../../../../assets/fonts/Inter.ttf");

    /// A world with a text input holding `text`, its caret at `at`.
    fn world_with(text: &str, at: usize) -> (World, Entity) {
        let mut world = World::new();
        world.init_resource::<FontCx>();
        world.init_resource::<LayoutCx>();
        // The selection is over a layout, which needs a font.
        let mut fonts = world.resource_mut::<FontCx>();
        let registered = fonts.collection.register_fonts(
            parley::fontique::Blob::from(INTER.to_vec()),
            None,
        );
        let family = fonts
            .collection
            .family_name(registered[0].0)
            .expect("a family")
            .to_owned();
        let mut field = EditableText::default();
        field.editor_mut().edit_styles().insert(
            parley::StyleProperty::FontFamily(
                parley::FontFamilyName::Named(family.into()).into(),
            ),
        );
        let node = world.spawn((field, Undoing::default())).id();
        retype(&mut world, node, text, (at, at));
        // What is shown at the start is no edit.
        let mut undoing = world.get_mut::<Undoing>(node).unwrap();
        undoing.last = text.into();
        undoing.selection = (at, at);
        (world, node)
    }

    /// Puts `text` in the input with `selection`, as typing does.
    fn retype(
        world: &mut World,
        node: Entity,
        text: &str,
        (anchor, caret): (usize, usize),
    ) {
        world.resource_scope(|world, mut fonts: Mut<FontCx>| {
            world.resource_scope(
                |world, mut layouts: Mut<LayoutCx>| {
                    let mut field =
                        world.get_mut::<EditableText>(node).unwrap();
                    field.editor_mut().set_text(text);
                    field
                        .editor_mut()
                        .driver(&mut fonts, &mut layouts.0)
                        .select_byte_range(anchor, caret);
                },
            );
        });
    }

    fn shown(
        world: &World,
        node: Entity,
    ) -> (String, (usize, usize)) {
        let field = world.get::<EditableText>(node).unwrap();
        (field.value().to_string(), selection_of(field))
    }

    #[test]
    fn undo_puts_back_the_text_with_its_caret_and_selection() {
        let (mut world, node) = world_with("hello world", 5);
        // Typed over a selection of "world".
        retype(&mut world, node, "hello x", (7, 7));
        world.get_mut::<Undoing>(node).unwrap().selection = (6, 11);
        track(&mut world, node);
        step(&mut world, node, Direction::Undo);
        assert_eq!(
            shown(&world, node),
            ("hello world".into(), (6, 11))
        );
        step(&mut world, node, Direction::Redo);
        assert_eq!(shown(&world, node).0, "hello x");
    }

    #[test]
    fn a_pasted_character_and_one_after_a_caret_move_are_own_steps() {
        let (mut world, node) = world_with("", 0);
        retype(&mut world, node, "a", (1, 1));
        track(&mut world, node);
        // One character pasted: not a part of the typing run.
        world.get_mut::<Undoing>(node).unwrap().clipped = true;
        retype(&mut world, node, "ab", (2, 2));
        track(&mut world, node);
        world.get_mut::<Undoing>(node).unwrap().clipped = false;
        step(&mut world, node, Direction::Undo);
        assert_eq!(shown(&world, node).0, "a");
        step(&mut world, node, Direction::Undo);
        assert_eq!(shown(&world, node).0, "");
        step(&mut world, node, Direction::Redo);
        step(&mut world, node, Direction::Redo);
        // Typing, then the caret moves, then typing again.
        retype(&mut world, node, "abc", (3, 3));
        track(&mut world, node);
        retype(&mut world, node, "abc", (0, 0));
        track(&mut world, node);
        retype(&mut world, node, "dabc", (1, 1));
        track(&mut world, node);
        step(&mut world, node, Direction::Undo);
        assert_eq!(shown(&world, node), ("abc".into(), (0, 0)));
    }
}
