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
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::observer::On;
use bevy::ecs::query::{Changed, Has, Or, With};
use bevy::ecs::system::{Commands, Query, Res};
use bevy::ecs::world::{DeferredWorld, World};
use bevy::input::ButtonInput;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{
    FocusCause, FocusGained, FocusLost, FocusedInput, InputFocus,
};
use bevy::text::{
    EditableText, FontCx, LayoutCx, LineBreak, TextEdit, TextLayout,
    TextReadWriteMode, apply_text_edits,
};
use bevy::time::{Real, Time};
use bevy::ui::{InteractionDisabled, Node, px};
use bevy::window::SystemCursorIcon;
use fynix::element;

use super::history::{self, Change, Direction, History};
use super::label::PatchTextSize;
use crate::Bevy;
use crate::accessibility::{Role, describe};
use crate::cursor::EntityCursor;
use crate::mounted::refresh;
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

/// The undo history of the [`EditableText`] on its node, which the
/// undo and redo keys step through. A [`TextInput`] has one, and any
/// other `EditableText` gets one by inserting it.
///
/// A key with no step to take propagates, so an app may observe it at
/// the window for its own undo.
///
/// The steps of a [`TextInput`] are kept while something other than a
/// text has the focus, such as a menu that undoes. They end with
/// Enter and Escape, and when another one gets the focus.
#[derive(Component, Default)]
#[component(on_add = start_history)]
pub struct TextHistory {
    steps: History<Snapshot>,
    /// The steps to take that no key requested.
    requested: Vec<Direction>,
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

impl TextHistory {
    /// Forgets every step, as after `text` was written into the node
    /// from outside with the selection `from` one byte to another.
    pub fn reset(&mut self, text: &str, selection: (usize, usize)) {
        self.steps.reset();
        self.requested.clear();
        self.last = text.into();
        self.selection = selection;
        self.composed = false;
        self.clipped = false;
    }

    /// Has `text` in place of what was typed, as the handler wrote
    /// it, with the same steps to undo.
    fn rewrite(&mut self, text: String) {
        self.last = text;
        self.selection = (0, 0);
        self.steps.break_run();
    }

    /// Goes back one step before the next layout, as the undo key
    /// does. The resulting text of a [`TextInput`] nobody is editing
    /// goes to its handler. A read-only text stays as it is.
    pub fn undo(&mut self) {
        self.requested.push(Direction::Undo);
    }

    /// Goes forward to what was undone last, as [`undo`](Self::undo)
    /// goes back.
    pub fn redo(&mut self) {
        self.requested.push(Direction::Redo);
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        self.steps.can_step(Direction::Undo)
    }

    /// Whether there is an undone step to redo.
    pub fn can_redo(&self) -> bool {
        self.steps.can_step(Direction::Redo)
    }

    /// Whether there is a step to go in the direction `way`, given
    /// the `field` on its node.
    fn can_step(&self, way: Direction, field: &EditableText) -> bool {
        // An edit that is not tracked yet, or not applied, is a step
        // to undo.
        let is_edited = field.pending_paste.is_some()
            || field
                .pending_edits
                .iter()
                .any(|edit| is_changed_by(field, edit))
            || field.value() != self.last.as_str();
        match way {
            Direction::Undo => is_edited || self.steps.can_step(way),
            Direction::Redo => !is_edited && self.steps.can_step(way),
        }
    }
}

/// Whether `edit` replaces some of the text of `field`. An empty one
/// has nothing to erase.
fn is_changed_by(field: &EditableText, edit: &TextEdit) -> bool {
    let erases = matches!(
        edit,
        TextEdit::Backspace
            | TextEdit::BackspaceWord
            | TextEdit::Delete
            | TextEdit::DeleteWord
            | TextEdit::Cut
    );
    let is_empty = field.editor().raw_text().is_empty();
    edit.is_destructive() && !(erases && is_empty)
}

/// On a node with the observer of the undo and redo keys, which stays
/// when the node's [`TextHistory`] is removed.
#[derive(Component)]
struct AnswersKeys;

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
            TextHistory::default(),
            EntityCursor(SystemCursorIcon::Text),
            TabIndex(0),
        ))
        .observe(focus_gained)
        .observe(focus_lost)
        .observe(key);
    describe(world, node, |described| {
        described.set_role(Role::TextInput);
    });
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

/// Whether the text of `node` may be changed, given its mode and
/// whether interaction with it is disabled.
fn is_editable(
    mode: Option<&TextReadWriteMode>,
    disabled: bool,
) -> bool {
    !disabled
        && mode
            .is_none_or(|mode| *mode == TextReadWriteMode::Editable)
}

/// Writes what `node` shows when nobody is editing it into its
/// display.
pub(super) fn refresh_display(world: &mut World, node: Entity) {
    if let Some(shown) = display(world, node)
        && let Some(mut history) = world.get_mut::<TextHistory>(node)
    {
        // What is put there from outside is not an edit to undo.
        history.reset(&shown, (0, 0));
    }
}

/// [`refresh_display`] without a change of the history. Returns the
/// text if it is another one.
fn display(world: &mut World, node: Entity) -> Option<String> {
    let is_edited = is_editing(world, node);
    let mut entity = world.get_entity_mut(node).ok()?;
    let entry = entity.get::<Entry>()?;
    let shown = entry.display_text(entity.get::<NumberSpec>());
    if entry.displayed != shown
        && let Some(mut entry) = entity.get_mut::<Entry>()
    {
        entry.displayed.clone_from(&shown);
    }
    let mut text = entity.get_mut::<EditableText>()?;
    if text.value().to_string() == shown {
        return None;
    }
    text.editor_mut().set_text(&shown);
    if is_edited {
        text.queue_edit(TextEdit::TextEnd(false));
    }
    Some(shown)
}

/// The typing of one character that made `before` into `text`, with
/// the selection `now`, and the caret it was typed at. `None` for any
/// other change.
fn typing_of(
    now: (usize, usize),
    before: &str,
    text: &str,
) -> Option<(usize, Change)> {
    let added = text.len().checked_sub(before.len())?;
    let caret = now.1.checked_sub(added)?;
    let (start, end) = before.split_at_checked(caret)?;
    let typed = text.strip_prefix(start)?.strip_suffix(end)?;
    let change = history::typing(start, typed)?;
    (now.0 == now.1).then_some((caret, change))
}

/// Whether erasing before or after the caret made `before`, with
/// nothing selected in the selection `at`, into `text`, with the
/// selection `now`.
fn is_erasing(
    now: (usize, usize),
    at: (usize, usize),
    before: &str,
    text: &str,
) -> bool {
    let Some((start, end)) = text.split_at_checked(now.1) else {
        return false;
    };
    let erased = before
        .strip_prefix(start)
        .and_then(|rest| rest.strip_suffix(end));
    now.0 == now.1
        && at.0 == at.1
        && erased.is_some_and(|erased| {
            !erased.is_empty()
                && (at.1 == now.1 || at.1 == now.1 + erased.len())
        })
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
    let Some(mut history) = world.get_mut::<TextHistory>(node) else {
        return;
    };
    // What is composed is not in the text yet.
    if composing {
        history.composed = true;
        return;
    }
    if history.last == text {
        // The caret moved: the next letter starts a step.
        if history.selection != selection {
            history.selection = selection;
            history.steps.break_run();
        }
        return;
    }
    let before = core::mem::replace(&mut history.last, text.clone());
    let mut at =
        core::mem::replace(&mut history.selection, selection);
    let is_keyed = !history.composed && !history.clipped;
    let typing =
        typing_of(selection, &before, &text).filter(|_| is_keyed);
    history.composed = false;
    let change = match typing {
        Some((caret, change)) => {
            // The caret moved in the same frame.
            if at != (caret, caret) {
                at = (caret, caret);
                history.steps.break_run();
            }
            change
        }
        None if is_keyed
            && is_erasing(selection, at, &before, &text) =>
        {
            Change::Erasing
        }
        None => Change::Other,
    };
    history.steps.record((before, at), change, now);
}

/// The filter for a changed text or steps requested of its history.
type EditedOrRequested =
    Or<(Changed<EditableText>, Changed<TextHistory>)>;

/// Has each input whose text changed note it in its history, and
/// takes the steps requested of a history.
pub(crate) fn track_edits(
    changed: Query<Entity, EditedOrRequested>,
    mut commands: Commands,
) {
    for node in &changed {
        commands.queue(move |world: &mut World| {
            track(world, node);
            step_requested(world, node);
        });
    }
}

/// Applies several edits of one frame ahead of Bevy, which would make
/// one change of them.
pub(crate) fn track_each_edit(
    fields: Query<(Entity, &EditableText), With<TextHistory>>,
    mut commands: Commands,
) {
    for (node, field) in &fields {
        if field.pending_edits.len() > 1 {
            commands.queue(move |world: &mut World| {
                apply_edits(world, node);
            });
        }
    }
}

/// Takes the steps requested of the history of `node`.
fn step_requested(world: &mut World, node: Entity) {
    let requested = world
        .get_mut::<TextHistory>(node)
        .filter(|history| !history.requested.is_empty())
        .map(|mut history| core::mem::take(&mut history.requested))
        .unwrap_or_default();
    let is_editable = world.get_entity(node).is_ok_and(|node| {
        is_editable(
            node.get::<TextReadWriteMode>(),
            node.contains::<InteractionDisabled>(),
        )
    });
    if requested.is_empty() || !is_editable {
        return;
    }
    for way in requested {
        step(world, node, way);
    }
    if !is_editing(world, node) {
        commit(world, node, false);
    }
}

/// Applies the edits of `node` that Bevy has yet to apply, each as a
/// change of its own in the history. What comes after a paste that
/// the clipboard has yet to return stays pending.
fn apply_edits(world: &mut World, node: Entity) {
    track(world, node);
    let Some(mut field) = world.get_mut::<EditableText>(node) else {
        return;
    };
    let mut edits =
        core::mem::take(&mut field.pending_edits).into_iter();
    while let Some(edit) = edits.next() {
        let clips = matches!(edit, TextEdit::Cut | TextEdit::Paste);
        if let Some(mut field) = world.get_mut::<EditableText>(node) {
            field.queue_edit(edit);
        }
        set_clipped(world, node, clips);
        // Bevy's own system, for the filter of the field.
        let applied = world.run_system_cached(apply_text_edits);
        let Some(mut field) = world.get_mut::<EditableText>(node)
        else {
            return;
        };
        if applied.is_err() || field.pending_paste.is_some() {
            field.pending_edits.extend(edits);
            return;
        }
        track(world, node);
    }
    set_clipped(world, node, false);
}

/// Notes whether the changes of `node` from now on are pasted or cut.
fn set_clipped(world: &mut World, node: Entity, clips: bool) {
    track(world, node);
    if let Some(mut history) = world.get_mut::<TextHistory>(node)
        && history.clipped != clips
    {
        history.clipped = clips;
    }
}

/// Cancels the last edit of `node` that waits for the clipboard, or
/// the paste it waits for. Returns whether there was one.
fn cancel_edit(world: &mut World, node: Entity) -> bool {
    let Some(mut field) = world.get_mut::<EditableText>(node) else {
        return false;
    };
    if field.pending_paste.is_none() {
        return false;
    }
    let last = field
        .pending_edits
        .iter()
        .rposition(TextEdit::is_destructive);
    match last {
        Some(last) => field.pending_edits.truncate(last),
        None => field.pending_paste = None,
    }
    true
}

/// Drops the paste that `node` waits for, and the edits after it, as
/// its text is no longer edited.
fn drop_paste(world: &mut World, node: Entity) {
    if let Some(mut field) = world.get_mut::<EditableText>(node)
        && field.pending_paste.take().is_some()
    {
        field.pending_edits.clear();
    }
}

/// Goes back or forward one step in the text of `node`.
fn step(world: &mut World, node: Entity, way: Direction) {
    apply_edits(world, node);
    if way == Direction::Undo && cancel_edit(world, node) {
        return;
    }
    let Some(current) = world
        .get::<EditableText>(node)
        .filter(|field| !field.is_composing())
        .map(|field| {
            (field.value().to_string(), selection_of(field))
        })
    else {
        return;
    };
    let Some(mut history) = world.get_mut::<TextHistory>(node) else {
        return;
    };
    let stepped = match way {
        Direction::Undo => history.steps.undo(current),
        Direction::Redo => history.steps.redo(current),
    };
    let Some((text, (anchor, caret))) = stepped else {
        return;
    };
    history.last.clone_from(&text);
    history.selection = (anchor, caret);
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
        track(world, node);
        // The steps of the text edited before end.
        let mut inputs = world
            .query_filtered::<(Entity, &mut TextHistory), With<Entry>>(
            );
        for (other, mut history) in inputs.iter_mut(world) {
            if other != node
                && (history.can_undo() || history.can_redo())
            {
                history.steps.reset();
            }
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
            apply_edits(world, node);
            drop_paste(world, node);
            commit(world, node, false);
        }
    });
}

/// Bevy's own observer of the keys of a text input says whether they
/// propagate, and it observes them everywhere. Only an observer on
/// the node always runs after it.
fn start_history(mut world: DeferredWorld, context: HookContext) {
    let node = context.entity;
    if world.get::<AnswersKeys>(node).is_none() {
        world
            .commands()
            .entity(node)
            .insert(AnswersKeys)
            .observe(step_history);
    }
    restart_history(world, node);
}

/// Has the history of `node` start from the text that is there.
fn restart_history(mut world: DeferredWorld, node: Entity) {
    let Some((text, selection)) =
        world.get::<EditableText>(node).map(|field| {
            (field.value().to_string(), selection_of(field))
        })
    else {
        return;
    };
    if let Some(mut history) = world.get_mut::<TextHistory>(node) {
        history.reset(&text, selection);
    }
}

/// Steps through the [`TextHistory`] of the focused node on the undo
/// and redo keys.
fn step_history(
    mut key: On<FocusedInput<KeyboardInput>>,
    texts: Query<(
        &EditableText,
        &TextHistory,
        Option<&TextReadWriteMode>,
        Has<InteractionDisabled>,
    )>,
    keys: Option<Res<ButtonInput<Key>>>,
    mut commands: Commands,
) {
    let node = key.focused_entity;
    let Ok((text, history, mode, disabled)) = texts.get(node) else {
        return;
    };
    if !key.input.state.is_pressed()
        || text.is_composing()
        || !is_editable(mode, disabled)
    {
        return;
    }
    let mac = cfg!(target_os = "macos");
    let is_down = |held: Key| {
        keys.as_ref().is_some_and(|keys| keys.pressed(held))
    };
    let (command, other) = match mac {
        true => (Key::Super, Key::Control),
        false => (Key::Control, Key::Super),
    };
    let is_command = is_down(command);
    let clips = match &key.input.logical_key {
        Key::Paste | Key::Cut => true,
        Key::Character(typed) => {
            is_command
                && ["v", "x"]
                    .iter()
                    .any(|letter| typed.eq_ignore_ascii_case(letter))
        }
        _ => false,
    };
    if clips != history.clipped {
        commands.queue(move |world: &mut World| {
            set_clipped(world, node, clips);
        });
    }
    let Some(way) = history::direction(
        &key.input,
        is_command && !is_down(other) && !is_down(Key::Alt),
        is_down(Key::Shift),
        mac,
    ) else {
        return;
    };
    if history.can_step(way, text) {
        key.propagate(false);
        commands
            .queue(move |world: &mut World| step(world, node, way));
    }
}

fn key(
    key: On<FocusedInput<KeyboardInput>>,
    texts: Query<&EditableText>,
    mut commands: Commands,
) {
    let node = key.focused_entity;
    let composing =
        texts.get(node).is_ok_and(EditableText::is_composing);
    if !key.input.state.is_pressed() || composing {
        return;
    }
    let enter = match key.input.logical_key {
        Key::Enter => true,
        Key::Escape => false,
        _ => return,
    };
    commands.queue(move |world: &mut World| {
        apply_edits(world, node);
        drop_paste(world, node);
        if enter {
            commit(world, node, true);
        } else {
            refresh_display(world, node);
        }
        if let Some(mut entry) = world.get_mut::<Entry>(node) {
            entry.editing = false;
        }
        restart_history(world.into(), node);
        if let Some(mut focus) =
            world.get_resource_mut::<InputFocus>()
            && focus.get() == Some(node)
        {
            focus.clear();
        }
    });
}

/// Passes `text` to the handler of the text field `node`.
pub(super) fn write_text(
    world: &mut World,
    node: Entity,
    text: String,
) {
    if let Some(mut entry) = world.get_mut::<Entry>(node) {
        entry.text.clone_from(&text);
    }
    call::<TextCommit>(world, node, |commit, world| {
        (commit.0)(world, text);
    });
}

/// Passes `value` to the handler of the number field `node`.
pub(super) fn write_number(
    world: &mut World,
    node: Entity,
    value: f64,
) {
    call::<NumberChange>(world, node, |change, world| {
        (change.0)(world, value);
    });
}

/// Runs `write` on `node` for whoever requests a value without typing
/// it, and displays the resulting value in place of what is being
/// typed. An error says why it cannot be written.
pub(super) fn write_over(
    world: &mut World,
    node: Entity,
    write: impl FnOnce(&mut World, Entity),
) -> Result<(), String> {
    if !is_editable(world.get::<TextReadWriteMode>(node), false) {
        return Err("it is read-only".into());
    }
    apply_edits(world, node);
    drop_paste(world, node);
    write(world, node);
    refresh(world, node);
    refresh_display(world, node);
    // Nor can a draft be put back that is the value already.
    restart_history(world.into(), node);
    Ok(())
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
    let before = entry.displayed.clone();
    let unchanged = typed == before;
    match world.get::<NumberSpec>(node).copied() {
        None if always || !unchanged => {
            write_text(world, node, typed);
        }
        Some(spec) if !unchanged => {
            let parsed = typed.trim().parse::<f64>().ok();
            if let Some(value) = parsed.filter(|v| v.is_finite()) {
                write_number(world, node, spec.clamp(value));
            }
        }
        _ => {}
    }
    refresh(world, node);
    if let Some(mut entry) = world.get_mut::<Entry>(node) {
        entry.editing = false;
    }
    if let Some(shown) = display(world, node)
        && let Some(mut history) = world.get_mut::<TextHistory>(node)
    {
        if shown == before {
            history.reset(&shown, (0, 0));
        } else {
            history.rewrite(shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::clipboard::ClipboardRead;
    use bevy::ecs::query::With;
    use bevy::ecs::resource::Resource;
    use bevy::ecs::system::ResMut;
    use bevy::input::keyboard::KeyCode;
    use bevy::window::Window;

    use super::*;
    use crate::tests::{app, key_down, keyboard};

    #[test]
    fn a_text_change_is_typing_only_when_it_adds_one_character() {
        let caret_at = |now, before, text| {
            let typing = typing_of((now, now), before, text);
            typing.map(|(caret, change)| {
                let starts = Change::Typing { starts_word: true };
                (caret, change == starts)
            })
        };
        assert_eq!(caret_at(1, "", "a"), Some((0, true)));
        assert_eq!(caret_at(2, "a", "ab"), Some((1, false)));
        assert_eq!(caret_at(3, "a ", "a b"), Some((2, true)));
        assert_eq!(caret_at(2, "ac", "abc"), Some((1, false)));
        // Before the same letter, where the word starts.
        assert_eq!(caret_at(3, "a a", "a aa"), Some((2, true)));
        assert_eq!(caret_at(1, "ab", "a"), None);
        assert_eq!(caret_at(3, "abc", "xyz"), None);
        assert_eq!(caret_at(3, "a", "abc"), None);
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
        let node = world.spawn((field, TextHistory::default())).id();
        retype(&mut world, node, text, (at, at));
        // What is shown at the start is no edit.
        let mut history = world.get_mut::<TextHistory>(node).unwrap();
        history.reset(text, (at, at));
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
        world.get_mut::<TextHistory>(node).unwrap().selection =
            (6, 11);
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
    fn a_key_with_no_step_to_take_is_left_to_the_app() {
        let (mut world, node) = world_with("a", 1);
        let can = |world: &World, way| {
            let field = world.get::<EditableText>(node).unwrap();
            let history = world.get::<TextHistory>(node).unwrap();
            history.can_step(way, field)
        };
        assert!(!can(&world, Direction::Undo));
        // Typed, and not tracked yet.
        retype(&mut world, node, "ab", (2, 2));
        assert!(can(&world, Direction::Undo));
        step(&mut world, node, Direction::Undo);
        assert!(!can(&world, Direction::Undo));
        assert!(can(&world, Direction::Redo));

        // An empty text has nothing to erase.
        let (mut world, node) = world_with("", 0);
        let mut field = world.get_mut::<EditableText>(node).unwrap();
        field.queue_edit(TextEdit::BackspaceWord);
        let field = world.get::<EditableText>(node).unwrap();
        let history = world.get::<TextHistory>(node).unwrap();
        assert!(!history.can_step(Direction::Undo, field));
    }

    /// As Bevy's own observer does with a key it has no use for.
    fn leave_to_ancestors(mut key: On<FocusedInput<KeyboardInput>>) {
        key.propagate(true);
    }

    #[test]
    fn an_undo_key_that_takes_a_step_does_not_reach_the_window() {
        #[derive(Resource, Default)]
        struct Reached(usize);
        // Observers run in no particular order: one before the
        // field is there, and one after.
        for is_first in [true, false] {
            let mut app = app();
            keyboard(&mut app);
            app.init_resource::<Reached>()
                .init_resource::<FontCx>()
                .init_resource::<LayoutCx>();
            if is_first {
                app.add_observer(leave_to_ancestors);
            }
            let node = app
                .world_mut()
                .spawn((
                    EditableText::default(),
                    TextHistory::default(),
                ))
                // Attached again, a key still takes one step.
                .remove::<TextHistory>()
                .insert(TextHistory::default())
                .id();
            if !is_first {
                app.add_observer(leave_to_ancestors);
            }
            app.add_observer(
                |key: On<FocusedInput<KeyboardInput>>,
                 windows: Query<(), With<Window>>,
                 mut reached: ResMut<Reached>| {
                    let is_z = key.input.key_code == KeyCode::KeyZ;
                    if is_z && windows.contains(key.focused_entity) {
                        reached.0 += 1;
                    }
                },
            );
            app.insert_resource(InputFocus::from_entity(node));
            app.update();
            let undo = |app: &mut App| {
                let command = if cfg!(target_os = "macos") {
                    (KeyCode::SuperLeft, Key::Super)
                } else {
                    (KeyCode::ControlLeft, Key::Control)
                };
                key_down(app, command.0, command.1);
                let z = Key::Character("z".into());
                key_down(app, KeyCode::KeyZ, z);
                app.world().resource::<Reached>().0
            };
            for text in ["a", "ab"] {
                app.world_mut()
                    .get_mut::<EditableText>(node)
                    .unwrap()
                    .editor_mut()
                    .set_text(text);
                app.update();
            }
            for text in ["a", ""] {
                assert_eq!(undo(&mut app), 0, "the field took it");
                assert_eq!(shown(app.world(), node).0, text);
            }
            assert_eq!(undo(&mut app), 1, "nothing is left to undo");
        }
    }

    #[test]
    fn a_pasted_character_and_one_after_a_caret_move_are_own_steps() {
        let (mut world, node) = world_with("", 0);
        retype(&mut world, node, "a", (1, 1));
        track(&mut world, node);
        // One character pasted: not a part of the typing run.
        world.get_mut::<TextHistory>(node).unwrap().clipped = true;
        retype(&mut world, node, "ab", (2, 2));
        track(&mut world, node);
        world.get_mut::<TextHistory>(node).unwrap().clipped = false;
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
        // The caret moves and a letter is typed in one frame.
        retype(&mut world, node, "eabc", (1, 1));
        track(&mut world, node);
        retype(&mut world, node, "eabcf", (5, 5));
        track(&mut world, node);
        step(&mut world, node, Direction::Undo);
        assert_eq!(shown(&world, node), ("eabc".into(), (4, 4)));
    }

    #[test]
    fn an_undo_cancels_what_waits_for_the_clipboard() {
        let (mut world, node) = world_with("a", 1);
        let mut field = world.get_mut::<EditableText>(node).unwrap();
        field.pending_paste =
            Some(ClipboardRead::Pending(Default::default()));
        field.queue_edit(TextEdit::Insert("b".into()));
        let waits = |world: &World| {
            let field = world.get::<EditableText>(node).unwrap();
            (field.pending_paste.is_some(), field.pending_edits.len())
        };
        step(&mut world, node, Direction::Undo);
        assert_eq!(waits(&world), (true, 0));
        step(&mut world, node, Direction::Undo);
        assert_eq!(waits(&world), (false, 0));
        assert_eq!(shown(&world, node).0, "a");
    }

    #[test]
    fn a_history_starts_from_the_text_that_is_there() {
        let (mut world, node) = world_with("hello", 5);
        let mut entity = world.entity_mut(node);
        entity.remove::<TextHistory>();
        entity.insert(TextHistory::default());
        let history = entity.get::<TextHistory>().unwrap();
        assert!(!history.steps.can_step(Direction::Undo));
        assert_eq!(history.last, "hello");
        assert_eq!(history.selection, (5, 5));

        // Nor is a draft put back over a value requested since.
        retype(&mut world, node, "hello!", (6, 6));
        track(&mut world, node);
        write_over(&mut world, node, |_, _| {}).unwrap();
        let history = world.get::<TextHistory>(node).unwrap();
        assert!(!history.steps.can_step(Direction::Undo));
    }
}
