//! A box of editable text with [`Atom`]s between the words.
//!
//! The text is a [`Rich`](super::Rich) laid out by Bevy, with an
//! inline box for each atom, and the caret and selection are
//! parley's, over that layout. Bevy's `EditableText` is not used: its
//! layout has no inline boxes. It needs Bevy's `UiPlugin`, and
//! `DefaultPlugins` adds it.

mod content;
mod edit;
mod input;
mod mark;
mod paint;
mod scroll;

use core::ops::Range;
use core::time::Duration;

use bevy::app::{App, PostUpdate, PreUpdate, Update};
use bevy::clipboard::{Clipboard, ClipboardRead};
use bevy::color::Color;
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::Children;
use bevy::ecs::query::Changed;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::{
    Commands, NonSendMarker, Query, Res, ResMut,
};
use bevy::ecs::world::World;
use bevy::input::InputSystems;
use bevy::input::keyboard::Key;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::math::{Rect, Vec2};
use bevy::text::TextLayoutInfo;
use bevy::time::{Real, Time};
use bevy::ui::{
    FlexDirection, Node, Overflow, PositionType, UiRect, px,
};
use bevy::window::SystemCursorIcon;
use content::Content;
pub use content::{Caret, Piece, Plain, PlainAtom};
use edit::Edit;
use mark::Marking;
pub use mark::{Mark, MarkKind};
use parley::editing::Selection;
use parley::{Brush, Layout};
use scroll::{CaretReveal, MaxLines};

use super::atom::{Atom, AtomBox};
use super::field::{defaults, describe_placeholder};
use super::frame::{Frame, FrameProps, frame};
use super::history::{Direction, History};
use super::label::label;
use super::overlay::{DrawnLayout, sync_drawn_layout};
use super::rich::{Span, rich};
use super::text_input::call;
use crate::accessibility::{
    Action, Role, describe, on_action, requested_text,
};
use crate::cursor::EntityCursor;
use crate::prop::{Prop, component};
use crate::scroll::ScrollGoal;
use crate::tokens::{
    MotionTokens, SpacingTokens, SurfaceTokens, TextTokens, Tone,
};
use crate::{Bevy, Cx, Styled, View};

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(PreUpdate, input::ime.after(InputSystems))
        // Edits are made on the layout of the last frame, before
        // views are patched, so what is typed is laid out and drawn
        // in the frame it is typed.
        .add_systems(
            Update,
            (
                apply.in_set(crate::FynixSystems::Prepare),
                (notify, scroll::limit_height)
                    .in_set(crate::FynixSystems::PostMount),
            ),
        )
        .add_systems(
            PostUpdate,
            (scroll::reveal, paint::paint, paint::ime_window)
                .chain()
                .after(sync_drawn_layout),
        );
}

/// What Enter does in a [`RichFieldView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Enter {
    /// Starts a new line.
    #[default]
    Newline,
    /// Runs the submit handler, and Shift and Enter start a new line.
    Submit,
}

/// How high a line of text is, in its font size, before it is
/// rounded to a whole pixel, as [`rich`] lays it out.
const LINE_HEIGHT: f32 = 1.2;

type Handler = Box<dyn Fn(&mut World, Vec<Piece>) + Send + Sync>;

/// Run with the pieces of a field when its content changes.
#[derive(Component)]
struct OnChange(Handler);

/// Run with the pieces of a field when Enter submits it.
#[derive(Component)]
struct OnSubmit(Handler);

/// A field's content, caret and selection, on its root. A system that
/// holds a field's entity edits it through this.
#[derive(Component)]
pub struct RichField {
    content: Content,
    selection: Selection,
    /// A requested caret, which the layout has yet to show: the
    /// selection until the layout catches up.
    requested_caret: Option<usize>,
    pending: Vec<Edit>,
    /// The content and caret before each step of editing.
    history: History<(Content, usize)>,
    /// A paste the clipboard has yet to return, which the pending
    /// edits wait for.
    paste: Option<ClipboardRead>,
    /// What an input method is composing at the caret.
    preedit: Option<String>,
    /// The text of the placeholder, as high as its lines, in a box
    /// of its own.
    placeholder: Entity,
    /// The text node, whose layout the selection is over.
    text: Entity,
    enter: Enter,
    /// How many changes the content has had, and how many of them
    /// the change handler has been notified of.
    version: u64,
    notified: u64,
    caret: Entity,
    selection_shapes: Vec<Entity>,
    caret_color: Color,
    selection_color: Color,
    /// When the caret last moved, for it to blink from.
    caret_moved_at: Duration,
    /// See [`RichField::next_blink`].
    next_blink: Option<Duration>,
    /// Where the caret was when the view last scrolled to show it.
    last_revealed: Option<CaretReveal>,
    /// Where the pointer last pressed in the window, and how many
    /// presses in a row it was.
    last_press: Option<(Vec2, usize)>,
    /// The keys the field leaves to what it is in.
    passthrough_keys: Vec<Key>,
    /// What returns the marks of the text, if anything does.
    marking: Option<Marking>,
    /// The marks of the content as it is now.
    marks: Vec<Mark>,
    /// The marks drawn: those of the content without the hidden ones
    /// the selection shows.
    drawn: Vec<Mark>,
    focused: bool,
}

impl RichField {
    fn new(
        text: Entity,
        pieces: impl IntoIterator<Item = Piece>,
    ) -> Self {
        Self {
            content: Content::new(pieces),
            selection: Selection::default(),
            requested_caret: None,
            pending: Vec::new(),
            history: History::default(),
            paste: None,
            preedit: None,
            placeholder: Entity::PLACEHOLDER,
            text,
            enter: Enter::default(),
            version: 0,
            notified: 0,
            caret: Entity::PLACEHOLDER,
            selection_shapes: Vec::new(),
            caret_color: Color::WHITE,
            selection_color: Color::NONE,
            caret_moved_at: Duration::ZERO,
            next_blink: None,
            last_revealed: None,
            last_press: None,
            passthrough_keys: Vec::new(),
            marking: None,
            marks: Vec::new(),
            drawn: Vec::new(),
            focused: false,
        }
    }

    /// Notes that the content changed: the change handler is to be
    /// notified, and the marks are requested again.
    fn changed(&mut self) {
        self.version += 1;
        self.refresh_marks();
    }

    /// Requests the marks of the content as it is now.
    fn refresh_marks(&mut self) {
        self.marks =
            self.marking.as_ref().map_or_else(Vec::new, |marking| {
                mark::marks_of(marking, self.content.text())
            });
        self.redraw();
    }

    /// Draws the marks as the focus and the selection now require.
    fn redraw(&mut self) {
        let selected = self.focused.then(|| self.selected());
        let drawn = mark::visible_marks(&self.marks, selected);
        if drawn != self.drawn {
            self.drawn = drawn;
        }
    }

    /// The bytes selected, or where the caret is.
    fn selected(&self) -> Range<usize> {
        let len = self.content.len();
        let range = match self.requested_caret {
            Some(at) => at..at,
            None => self.selection.text_range(),
        };
        range.start.min(len)..range.end.min(len)
    }

    /// The marks drawn along the lines, a bar or a fill, in bytes of
    /// the layout, which contains the preedit at the caret.
    fn marks_in_layout(&self) -> Vec<Mark> {
        let mut marks = self
            .marks
            .iter()
            .filter(|mark| {
                matches!(
                    mark.kind,
                    MarkKind::Bar { .. } | MarkKind::Fill(_)
                )
            })
            .cloned()
            .collect::<Vec<_>>();
        let Some(preedit) = &self.preedit else {
            return marks;
        };
        let (at, len) = (self.caret_index(), preedit.len());
        for mark in &mut marks {
            let Range { start, end } = &mut mark.range;
            // The preedit is before a mark that starts at it.
            if *start >= at {
                *start += len;
            }
            if *end > at {
                *end += len;
            }
            *end = (*end).max(*start);
        }
        marks
    }

    /// What the field contains, in order, as text and atoms.
    pub fn pieces(&self) -> Vec<Piece> {
        self.content.pieces()
    }

    /// The text of the field with no atom in it, and where each atom
    /// stood in it: what an app sends.
    pub fn plain(&self) -> Plain {
        self.content.plain(0..self.content.len())
    }

    /// The text of the field with each atom as the text it copies as:
    /// what copying all of it writes to the clipboard.
    pub fn copy_text(&self) -> String {
        self.content.copy_text(0..self.content.len())
    }

    /// Whether the field contains no text and no atom.
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// Replaces the content, with the caret at its end. Edits still
    /// waiting are dropped.
    pub fn set_content(
        &mut self,
        pieces: impl IntoIterator<Item = Piece>,
    ) {
        self.content = Content::new(pieces);
        self.history.reset();
        self.requested_caret = Some(self.content.len());
        self.changed();
        self.pending.clear();
        self.paste = None;
        self.preedit = None;
    }

    /// Empties the field, as [`set_content`](Self::set_content) with
    /// nothing does.
    pub fn clear(&mut self) {
        self.set_content([]);
    }

    /// Inserts `atom` at the caret, in place of what is selected.
    pub fn insert_atom(&mut self, atom: Atom) {
        self.pending.push(Edit::InsertAtom(atom));
    }

    /// Types `text` at the caret, in place of what is selected.
    pub fn insert_text(&mut self, text: impl Into<String>) {
        self.pending.push(Edit::Commit(text.into()));
    }

    /// Removes the atoms with `key`. A caret after one of them
    /// stays by what it was by, and a selection is dropped.
    pub fn remove_atom(&mut self, key: impl Into<String>) {
        self.pending.push(Edit::RemoveAtom(key.into()));
    }

    /// Goes back one step of editing, as the undo key does.
    pub fn undo(&mut self) {
        self.pending.push(Edit::Undo);
    }

    /// Goes forward to what was undone last.
    pub fn redo(&mut self) {
        self.pending.push(Edit::Redo);
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_step(Direction::Undo)
    }

    /// Whether there is an undone step to redo.
    pub fn can_redo(&self) -> bool {
        self.history.can_step(Direction::Redo)
    }

    /// Moves the caret to `caret`, dropping the selection. Nothing
    /// happens for the side of an atom the field has none of.
    pub fn set_caret(&mut self, caret: Caret) {
        self.pending.push(Edit::SetCaret(caret));
    }

    /// The byte of [`Plain::text`] the caret is at, while nothing is
    /// selected and no input method is composing.
    pub fn caret(&self) -> Option<usize> {
        let collapsed = self.requested_caret.is_some()
            || self.selection.is_collapsed();
        if !collapsed || self.preedit.is_some() {
            return None;
        }
        Some(self.content.plain(0..self.caret_index()).text.len())
    }

    /// When the caret next appears or disappears, as the time elapsed
    /// in `Time<Real>`. `None` while there is no caret: without the
    /// focus, with text selected, or while an input method composes.
    /// An app that renders only when something changes renders a
    /// frame then.
    pub fn next_blink(&self) -> Option<Duration> {
        self.next_blink
    }

    /// Leaves `keys` to what the field is in, in place of what they
    /// do in it, as a list over it handles the arrows while it is
    /// open. It replaces the keys passed before. An input method
    /// receives every key while it composes, since Enter and the
    /// arrows pick among its candidates.
    pub fn pass_keys(&mut self, keys: impl IntoIterator<Item = Key>) {
        self.passthrough_keys = keys.into_iter().collect();
    }

    /// Whether there is nothing to show but a placeholder.
    fn shows_placeholder(&self) -> bool {
        self.content.is_empty() && self.preedit.is_none()
    }

    fn caret_index(&self) -> usize {
        self.requested_caret
            .unwrap_or_else(|| self.selection.focus().index())
            .min(self.content.len())
    }

    fn spans(&self) -> Vec<Span> {
        let preedit = self
            .preedit
            .as_deref()
            .map(|preedit| (self.caret_index(), preedit));
        self.content.spans(preedit, &self.drawn)
    }

    /// Whether `layout` is not yet the layout of the spans: it is not
    /// safe to query it about the content until it is.
    fn is_stale<B: Brush>(&self, layout: &Layout<B>) -> bool {
        let expected = self.content.len()
            + self.preedit.as_ref().map_or(0, String::len);
        layout
            .len()
            .checked_sub(1)
            .and_then(|last| layout.get(last))
            .is_none_or(|line| {
                let end = line.text_range().end;
                // An empty text is laid out with one character.
                end != expected && !(expected == 0 && end == 1)
            })
    }
}

/// An editable box of text and atoms, in a [`Frame`] drawn as a
/// [`TextField`](super::TextField) is.
///
/// It is not bound to a value: what it contains is read and changed
/// through its [`RichField`]. It wraps its lines, and grows with
/// them, up to [`max_lines`](Self::max_lines).
pub struct RichFieldView {
    pub frame: Frame,
    placeholder: Prop<String>,
    enter: Enter,
    max_lines: Option<usize>,
    initial_content: Vec<Piece>,
    on_change: Option<Handler>,
    on_submit: Option<Handler>,
    marking: Option<Marking>,
}

/// An empty field of text and atoms.
pub fn rich_field() -> RichFieldView {
    RichFieldView {
        frame: Frame::unset(),
        placeholder: Prop::Unset,
        enter: Enter::default(),
        max_lines: None,
        initial_content: Vec::new(),
        on_change: None,
        on_submit: None,
        marking: None,
    }
}

impl RichFieldView {
    /// What shows, dim, while the field is empty.
    pub fn placeholder(
        mut self,
        placeholder: impl Into<Prop<String>>,
    ) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// What Enter does in the field.
    pub fn enter(mut self, enter: Enter) -> Self {
        self.enter = enter;
        self
    }

    /// How many lines of its text it is high at most, before it
    /// scrolls to keep the caret's line in view. It grows without end
    /// when unset. A line with an atom taller than the text is
    /// taller, so the field fits fewer of those, and its height
    /// never changes with the lines in view.
    pub fn max_lines(mut self, lines: usize) -> Self {
        self.max_lines = Some(lines.max(1));
        self
    }

    /// What the field contains at first.
    pub fn content(
        mut self,
        pieces: impl IntoIterator<Item = Piece>,
    ) -> Self {
        self.initial_content = pieces.into_iter().collect();
        self
    }

    /// Runs `on_change` with what the field contains each time it
    /// changes, whether typed, pasted or set.
    pub fn on_change(
        mut self,
        on_change: impl Fn(&mut World, Vec<Piece>) + Send + Sync + 'static,
    ) -> Self {
        self.on_change = Some(Box::new(on_change));
        self
    }

    /// Runs `on_submit` with what the field contains when Enter
    /// submits it, as [`Enter::Submit`] specifies.
    pub fn on_submit(
        mut self,
        on_submit: impl Fn(&mut World, Vec<Piece>) + Send + Sync + 'static,
    ) -> Self {
        self.on_submit = Some(Box::new(on_submit));
        self
    }

    /// Draws the text with the marks `marks` returns, called again
    /// each time the text changes, not as the caret moves. It is
    /// passed the text with a
    /// zero-width space where each atom stands, and its marks' ranges
    /// are bytes of it.
    pub fn marks(
        mut self,
        marks: impl Fn(&str) -> Vec<Mark> + Send + Sync + 'static,
    ) -> Self {
        self.marking = Some(std::sync::Arc::new(marks));
        self
    }
}

impl FrameProps for RichFieldView {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

impl<T> View<Bevy, T> for RichFieldView
where
    T: TextTokens
        + SurfaceTokens
        + SpacingTokens
        + MotionTokens
        + Send
        + Sync
        + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        cx.scope(|cx| {
            cx.defaults(|cx| {
                cx.root(defaults);
                // The room a one-line text field has above and below
                // its text inside its border, kept as the field
                // grows.
                cx.root(|cx| {
                    cx.set::<Frame>(|frame, theme: &T| {
                        let line =
                            (theme.body_size() * LINE_HEIGHT).round();
                        let vertical_padding =
                            ((theme.row_height() - line - 2.0) / 2.0)
                                .max(0.0);
                        frame.padding(UiRect::axes(
                            px(theme.gap()),
                            px(vertical_padding),
                        ))
                    });
                });
            });
            let root = cx.build(self.frame);
            let mut field = RichField::new(
                Entity::PLACEHOLDER,
                self.initial_content,
            );
            field.enter = self.enter;
            field.marking = self.marking;
            field.refresh_marks();
            let theme = cx.theme();
            field.caret_color = theme.tone(Tone::Body);
            field.selection_color = theme.selection();
            cx.world.entity_mut(root).insert(field);

            let spans = component::<RichField, _>(root, |field| {
                field.map(RichField::spans).unwrap_or_default()
            });
            let body = cx.under(root, |cx| {
                cx.build(
                    // A column, so the text is as wide as the box
                    // and Bevy breaks its lines at that width only.
                    rich(spans)
                        .atoms()
                        .direction(FlexDirection::Column)
                        .grow(1.0)
                        .min_width(px(0.0))
                        // Not clipped across, so a bar drawn left of
                        // the text, as a quote's, shows in the
                        // padding.
                        .overflow(Overflow::scroll_y()),
                )
            });
            cx.world.entity_mut(body).insert(ScrollGoal::default());
            let text = cx
                .world
                .get::<Children>(body)
                .and_then(|kids| kids.first().copied())
                .expect("the text of the field");
            // As high as its lines, which the box scrolls over, not
            // shrunk to the box: a press below it would be held to
            // the line there.
            if let Some(mut node) = cx.world.get_mut::<Node>(text) {
                node.flex_shrink = 0.0;
            }
            let placeholder_opacity =
                component::<RichField, _>(root, |field| {
                    field.is_some_and(RichField::shows_placeholder)
                })
                .map(|blank| if blank { 1.0 } else { 0.0 });
            let (holder, placeholder) = cx.under(body, |cx| {
                // A column, so the text is as wide as the box.
                // `scroll::limit_height` sets how high the box is.
                let holder = cx.build(
                    frame()
                        .position(PositionType::Absolute)
                        .direction(FlexDirection::Column)
                        .overflow(Overflow::clip())
                        .inset(UiRect::all(px(0.0))),
                );
                let shown = cx.under(holder, |cx| {
                    cx.build(
                        label(self.placeholder)
                            .wrap(true)
                            .tone(Tone::Faint)
                            .opacity(placeholder_opacity),
                    )
                });
                (holder, shown)
            });
            if let Some(mut node) =
                cx.world.get_mut::<Node>(placeholder)
            {
                node.flex_shrink = 0.0;
            }
            let caret = paint::spawn_caret(cx.world, body);
            let shapes = paint::spawn_shapes(cx.world, body);

            let mut entity = cx.world.entity_mut(root);
            if let Some(mut field) = entity.get_mut::<RichField>() {
                field.placeholder = placeholder;
                field.text = text;
                field.caret = caret;
                field.selection_shapes = shapes;
                field.notified = field.version;
            }
            entity.insert((
                TabIndex(0),
                EntityCursor(SystemCursorIcon::Text),
            ));
            entity
                .observe(input::key)
                .observe(input::press)
                .observe(input::drag)
                .observe(input::focus_gained)
                .observe(input::focus_lost);
            if let Some(on_change) = self.on_change {
                entity.insert(OnChange(on_change));
            }
            if let Some(on_submit) = self.on_submit {
                entity.insert(OnSubmit(on_submit));
            }
            if let Some(lines) = self.max_lines {
                entity.insert(MaxLines(lines));
            }
            describe_placeholder(cx, root, holder, placeholder);
            make_accessible(cx.world, root);
            root
        })
    }
}

/// Describes the field at `root`, and has it answer a new text.
fn make_accessible(world: &mut World, root: Entity) {
    describe(world, root, |described| {
        described.set_role(Role::MultilineTextInput);
    });
    on_action(
        world,
        root,
        Action::SetValue,
        Box::new(|world, root, data| {
            let text = requested_text(data)?;
            if let Some(mut field) = world.get_mut::<RichField>(root)
            {
                field.set_content([Piece::Text(text)]);
            }
            Ok(())
        }),
    );
}

/// Runs the handler of each field whose content changed.
fn notify(
    fields: Query<(Entity, &RichField), Changed<RichField>>,
    mut commands: Commands,
) {
    for (node, field) in &fields {
        if field.version == field.notified {
            continue;
        }
        commands.queue(move |world: &mut World| {
            let Some(mut field) = world.get_mut::<RichField>(node)
            else {
                return;
            };
            if field.version == field.notified {
                return;
            }
            field.notified = field.version;
            let pieces = field.pieces();
            call::<OnChange>(world, node, |change, world| {
                (change.0)(world, pieces);
            });
        });
    }
}

/// Applies the edits the fields have queued, on the layout of
/// their text. A change to the content defers the rest to the next
/// frame, when the layout reflects it.
fn apply(
    mut fields: Query<&mut RichField>,
    texts: Query<(&DrawnLayout, &TextLayoutInfo)>,
    atom_boxes: Query<&AtomBox>,
    mut clipboard: Option<ResMut<Clipboard>>,
    time: Option<Res<Time<Real>>>,
    // The system clipboard is read and written on the main thread
    // alone: AppKit's pasteboard is not safe on any other.
    _main_thread: NonSendMarker,
) {
    for mut field in &mut fields {
        let untracked = field.bypass_change_detection();
        if let Some(read) = untracked.paste.as_mut() {
            let result = read.poll_result();
            if matches!(read, ClipboardRead::Pending(_)) {
                continue;
            }
            untracked.paste = None;
            if let Some(Ok(text)) = result
                && !text.is_empty()
            {
                untracked.pending.insert(
                    0,
                    Edit::Commit(edit::normalize_line_breaks(&text)),
                );
            }
        }
        if field.bypass_change_detection().pending.is_empty() {
            continue;
        }
        let Ok((drawn_layout, info)) = texts.get(field.text) else {
            continue;
        };
        let layout = &drawn_layout.0;
        if field.is_stale(layout) {
            continue;
        }
        let boxes = info
            .inline_boxes
            .iter()
            .map(|(entity, _, rect)| {
                atom_boxes
                    .get(*entity)
                    .map_or(*rect, |atom_box| atom_box.view_rect)
            })
            .collect::<Vec<Rect>>();
        field.caret_moved_at = time
            .as_ref()
            .map_or(Duration::ZERO, |time| time.elapsed());
        while !field.pending.is_empty() {
            let edit = field.pending.remove(0);
            if field.apply(
                edit,
                layout,
                &boxes,
                clipboard.as_deref_mut(),
            ) {
                break;
            }
        }
        field.redraw();
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::{IntoSystem, System};
    use bevy::ecs::world::World;

    #[test]
    fn edits_access_the_clipboard_on_the_main_thread_only() {
        let mut system = IntoSystem::into_system(super::apply);
        system.initialize(&mut World::new());
        assert!(!system.is_send());
    }
}
