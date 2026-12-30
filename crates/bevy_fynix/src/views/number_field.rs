//! A number edited by dragging across it, or by typing into it.

use core::marker::PhantomData;

use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::observer::On;
use bevy::ecs::system::Commands;
use bevy::ecs::world::World;
use bevy::input_focus::{FocusGained, FocusLost};
use bevy::picking::Pickable;
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerDragEnd,
};
use bevy::picking::pointer::PointerButton;
use bevy::text::{EditableText, TextEdit};
use bevy::window::SystemCursorIcon;

use super::field::build_field;
use super::frame::{Frame, FrameProps};
use super::label::label;
use super::text_input::{
    Entry, NumberChange, NumberSpec, TextInput, focus, is_editing,
    refresh_display, write_number, write_over,
};
use crate::accessibility::{
    Action, ActionData, Role, describe, on_action, requested_number,
};
use crate::cursor::{EntityCursor, OverrideCursor};
use crate::prop::Binding;
use crate::tokens::{
    MotionTokens, SpacingTokens, SurfaceTokens, TextTokens, Tone,
};
use crate::{Bevy, Cx, Styled, View};

/// How far a press must move sideways before it drags rather than
/// clicks, in logical pixels.
const SLOP: f32 = 3.0;

/// How many glyphs wide a number field is, when its frame has no
/// width.
const VISIBLE_WIDTH: f32 = 8.0;

const DRAG_CURSOR: EntityCursor =
    EntityCursor(SystemCursorIcon::EwResize);
const TEXT_CURSOR: EntityCursor =
    EntityCursor(SystemCursorIcon::Text);

/// A number a [`NumberField`] can edit. The field works on `f64`
/// inside, so an integer wider than 53 bits loses its low digits.
pub trait Number: Copy + Send + Sync + 'static {
    /// Whether the value is whole.
    const INTEGER: bool;
    /// The least value the type represents, as an `f64`.
    const MIN: f64;
    /// The greatest value the type represents, as an `f64`.
    const MAX: f64;
    /// What one pixel of dragging changes the value by, unless set.
    const STEP: f64;
    /// How many decimals the value is shown with, unless set.
    const PRECISION: Option<usize>;

    fn to_f64(self) -> f64;

    /// The value nearest `value`. A whole number is rounded, and
    /// clamped to the range of its type.
    fn from_f64(value: f64) -> Self;
}

macro_rules! impl_integer_number {
    ($($int:ty),*) => {$(
        impl Number for $int {
            const INTEGER: bool = true;
            const MIN: f64 = <$int>::MIN as f64;
            const MAX: f64 = <$int>::MAX as f64;
            const STEP: f64 = 1.0;
            const PRECISION: Option<usize> = Some(0);

            fn to_f64(self) -> f64 {
                self as f64
            }

            fn from_f64(value: f64) -> Self {
                value.round() as $int
            }
        }
    )*};
}

impl_integer_number!(i32, i64, u32, u64, usize);

impl Number for f64 {
    const INTEGER: bool = false;
    const MIN: f64 = f64::NEG_INFINITY;
    const MAX: f64 = f64::INFINITY;
    const STEP: f64 = 0.01;
    const PRECISION: Option<usize> = None;

    fn to_f64(self) -> f64 {
        self
    }

    fn from_f64(value: f64) -> Self {
        value
    }
}

impl Number for f32 {
    const INTEGER: bool = false;
    const MIN: f64 = f64::NEG_INFINITY;
    const MAX: f64 = f64::INFINITY;
    const STEP: f64 = 0.01;
    const PRECISION: Option<usize> = None;

    // Through the shortest text, so 0.1f32 reads as 0.1 and not as
    // the f64 nearest to the f32.
    fn to_f64(self) -> f64 {
        self.to_string().parse().unwrap_or(f64::from(self))
    }

    fn from_f64(value: f64) -> Self {
        value as f32
    }
}

/// A number in a [`Frame`], with two modes. In drag mode, which it
/// starts in, dragging sideways moves the value by a step per pixel.
/// A click without a drag, or tabbing in, switches to input mode: the
/// value is typed like a [`TextField`](super::TextField) and parsed
/// when Enter is pressed or focus leaves, and dragging does nothing.
/// What cannot be parsed as a number restores the old value.
///
/// A whole number type is rounded when dragged or typed, and shown
/// with no decimals.
pub struct NumberField<N: Number = f64> {
    pub frame: Frame,
    input: TextInput,
    change: NumberChange,
    spec: NumberSpec,
    unit: String,
    number: PhantomData<fn() -> N>,
}

/// What the value of the input on its node is measured in.
#[derive(Component)]
pub(crate) struct Unit(pub String);

/// A [`NumberField`] showing `value`, and writing the value dragged
/// or typed.
pub fn number_field<N: Number>(value: Binding<N>) -> NumberField<N> {
    let value = value.map(N::to_f64, N::from_f64);
    NumberField {
        frame: Frame::unset(),
        input: TextInput::unset().number(value.value),
        change: NumberChange(value.write),
        spec: NumberSpec {
            step: N::STEP,
            precision: N::PRECISION,
            min: N::MIN,
            max: N::MAX,
            integer: N::INTEGER,
        },
        unit: String::new(),
        number: PhantomData,
    }
}

impl<N: Number> NumberField<N> {
    /// How much one pixel of dragging changes the value. 0.01 for a
    /// float and 1 for a whole number when unset.
    pub fn step(mut self, step: N) -> Self {
        self.spec.step = step.to_f64();
        self
    }

    /// How many decimals the value is shown with. As many as it
    /// needs for a float when unset. A whole number has none.
    pub fn precision(mut self, precision: usize) -> Self {
        self.spec.precision = Some(precision);
        self
    }

    /// The least and the most the value can be, whether dragged or
    /// typed.
    pub fn range(mut self, min: N, max: N) -> Self {
        self.spec.min = min.to_f64();
        self.spec.max = max.to_f64();
        self
    }
}

impl<N: Number> NumberField<N> {
    /// What the value is measured in, shown dim after it.
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }
}

impl<N: Number> FrameProps for NumberField<N> {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// A drag under way on a field's root.
#[derive(Component)]
struct Scrub {
    /// The value when the drag began.
    start: f64,
    /// The value it last reached.
    last: f64,
}

/// Moves the value `dx` pixels' worth from where the drag began, once
/// the drag is past the slop. Input mode leaves it alone.
fn scrub(world: &mut World, root: Entity, input: Entity, dx: f32) {
    if is_editing(world, input) {
        return;
    }
    let Some(spec) = world.get::<NumberSpec>(input).copied() else {
        return;
    };
    let (start, last) = match world.get::<Scrub>(root) {
        Some(scrub) => (scrub.start, scrub.last),
        None => {
            if dx.abs() < SLOP {
                return;
            }
            let start = world
                .get::<Entry>(input)
                .and_then(|entry| entry.number)
                .unwrap_or(0.0);
            world
                .entity_mut(root)
                .insert(Scrub { start, last: start });
            world.resource_mut::<OverrideCursor>().0 =
                Some(DRAG_CURSOR.0);
            (start, start)
        }
    };
    let value = spec.clamp(start + f64::from(dx).round() * spec.step);
    if value == last {
        return;
    }
    if let Some(mut scrub) = world.get_mut::<Scrub>(root) {
        scrub.last = value;
    }
    write_number(world, input, value);
}

/// Describes `input` and has it answer a new value and a step either
/// way.
fn make_accessible(
    world: &mut World,
    input: Entity,
    spec: NumberSpec,
) {
    describe(world, input, |described| {
        described.set_role(Role::SpinButton);
        described.set_numeric_value_step(spec.step);
        if spec.min.is_finite() {
            described.set_min_numeric_value(spec.min);
        }
        if spec.max.is_finite() {
            described.set_max_numeric_value(spec.max);
        }
    });
    on_action(
        world,
        input,
        Action::SetValue,
        Box::new(move |world, input, data| {
            let bare = without_unit(world, input, data);
            let value = requested_number(bare.as_ref().or(data))?;
            if value < spec.min || value > spec.max {
                return Err(format!(
                    "{value} is not from {} to {}",
                    spec.min, spec.max
                ));
            }
            write_over(world, input, |world, input| {
                write_number(world, input, spec.clamp(value));
            });
            Ok(())
        }),
    );
    for (action, steps) in
        [(Action::Increment, 1.0), (Action::Decrement, -1.0)]
    {
        on_action(
            world,
            input,
            action,
            Box::new(move |world, input, _| {
                let value = world
                    .get::<Entry>(input)
                    .and_then(|entry| entry.number)
                    .unwrap_or(0.0);
                let value = spec.clamp(value + steps * spec.step);
                write_over(world, input, |world, input| {
                    write_number(world, input, value);
                });
                Ok(())
            }),
        );
    }
}

/// `data` without the unit of the number in `input` at its end.
fn without_unit(
    world: &World,
    input: Entity,
    data: Option<&ActionData>,
) -> Option<ActionData> {
    let Some(ActionData::Value(text)) = data else {
        return None;
    };
    let unit = &world.get::<Unit>(input)?.0;
    let bare = text.trim().strip_suffix(unit.as_str())?;
    Some(ActionData::Value(bare.trim().into()))
}

/// Switches to input mode, with the whole value selected to type
/// over, unless the click ended a drag.
fn start_typing(world: &mut World, root: Entity, input: Entity) {
    if world.get::<Scrub>(root).is_some() || is_editing(world, input)
    {
        return;
    }
    focus(world, input);
    if let Some(mut text) = world.get_mut::<EditableText>(input) {
        text.queue_edit(TextEdit::SelectAll);
    }
}

/// Switches the field to input mode, where its text is pickable and
/// the root shows the text cursor, or back to drag mode.
fn set_input_mode(
    world: &mut World,
    root: Entity,
    input: Entity,
    on: bool,
) {
    if let Ok(mut input) = world.get_entity_mut(input) {
        input.insert(if on {
            Pickable::default()
        } else {
            Pickable::IGNORE
        });
    }
    if let Ok(mut root) = world.get_entity_mut(root) {
        root.insert(if on { TEXT_CURSOR } else { DRAG_CURSOR });
    }
}

impl<T, N: Number> View<Bevy, T> for NumberField<N>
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
        let (root, input) =
            build_field(cx, self.frame, self.input, VISIBLE_WIDTH);
        if !self.unit.is_empty() {
            cx.world
                .entity_mut(input)
                .insert(Unit(self.unit.clone()));
            let shown = cx.under(root, |cx| {
                let size = cx.theme().small_size();
                cx.build(
                    label(self.unit)
                        .tone(Tone::Faint)
                        .size(size)
                        .wrap(false),
                )
            });
            cx.world.entity_mut(shown).insert(Pickable::IGNORE);
            // Said with the value.
            describe(cx.world, shown, accesskit::Node::set_hidden);
        }
        let world = &mut *cx.world;
        make_accessible(world, input, self.spec);
        world.entity_mut(input).insert((
            self.change,
            self.spec,
            Pickable::IGNORE,
        ));
        world
            .entity_mut(input)
            .observe(
                move |_: On<FocusGained>, mut commands: Commands| {
                    commands.queue(move |world: &mut World| {
                        set_input_mode(world, root, input, true);
                    });
                },
            )
            .observe(
                move |_: On<FocusLost>, mut commands: Commands| {
                    commands.queue(move |world: &mut World| {
                        set_input_mode(world, root, input, false);
                    });
                },
            );
        world
            .entity_mut(root)
            .insert(DRAG_CURSOR)
            .observe(
                move |drag: On<PointerDrag>,
                      mut commands: Commands| {
                    if drag.button != PointerButton::Primary {
                        return;
                    }
                    let dx = drag.distance.x;
                    commands.queue(move |world: &mut World| {
                        scrub(world, root, input, dx);
                    });
                },
            )
            .observe(
                move |_: On<PointerDragEnd>,
                      mut commands: Commands| {
                    commands.queue(move |world: &mut World| {
                        if let Ok(mut root) =
                            world.get_entity_mut(root)
                        {
                            root.remove::<Scrub>();
                        }
                        world.resource_mut::<OverrideCursor>().0 =
                            None;
                    });
                },
            )
            .observe(
                move |click: On<PointerClick>,
                      mut commands: Commands| {
                    if click.button != PointerButton::Primary {
                        return;
                    }
                    commands.queue(move |world: &mut World| {
                        start_typing(world, root, input);
                    });
                },
            );
        refresh_display(world, input);
        root
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::resource::Resource;
    use lenz::Lenz;

    use super::super::field::fixtures::*;
    use super::*;
    use crate::accessibility::perform;
    use crate::{bind_resource, mount, resource};

    #[derive(Resource)]
    struct Level(f64);

    #[derive(Resource, Default)]
    struct Changes(Vec<f64>);

    fn field(
        app: &mut App,
        build: impl FnOnce(NumberField) -> NumberField,
    ) -> Entity {
        app.insert_resource(Level(5.0)).init_resource::<Changes>();
        let field = number_field(Binding::new(
            resource::<Level, _>(|level| level.0),
            |world, value| {
                world.resource_mut::<Level>().0 = value;
                world.resource_mut::<Changes>().0.push(value);
            },
        ));
        mount::<Plain>(app.world_mut(), build(field))
    }

    fn changes(app: &App) -> Vec<f64> {
        app.world().resource::<Changes>().0.clone()
    }

    fn level(app: &App) -> f64 {
        app.world().resource::<Level>().0
    }

    fn cursor(app: &App, root: Entity) -> SystemCursorIcon {
        app.world().get::<EntityCursor>(root).unwrap().0
    }

    #[test]
    fn a_drag_changes_the_value_by_a_step_per_pixel() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(0.5));
        let input = input_of(&app, root);

        drag(&mut app, root, 10.0);
        assert_eq!(changes(&app), [10.0]);
        assert_eq!(displayed_text(&app, input), "10");

        drag(&mut app, root, 4.0);
        assert_eq!(changes(&app), [10.0, 7.0], "from where it began");
        assert_eq!(level(&app), 7.0);
        assert_eq!(displayed_text(&app, input), "7");
    }

    #[test]
    fn a_drag_ends_and_the_next_begins_from_the_new_value() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));

        drag(&mut app, root, 10.0);
        drag_end(&mut app, root);
        drag(&mut app, root, 4.0);

        assert_eq!(level(&app), 19.0);
    }

    #[test]
    fn a_dropped_write_leaves_the_bound_value_shown() {
        let mut app = app();
        let field =
            number_field(Binding::new(5.0, |_, _| {})).step(1.0);
        let root = mount::<Plain>(app.world_mut(), field);
        let input = input_of(&app, root);

        drag(&mut app, root, 10.0);
        assert_eq!(displayed_text(&app, input), "5");

        type_into(&mut app, input, "7");
        enter(&mut app);
        assert_eq!(displayed_text(&app, input), "5");
    }

    #[test]
    fn a_requested_value_replaces_what_is_being_typed() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));
        let input = input_of(&app, root);
        type_into(&mut app, input, "6");
        let value = Some(ActionData::NumericValue(10.0));
        perform(app.world_mut(), input, Action::SetValue, value)
            .unwrap();
        assert_eq!(displayed_text(&app, input), "10");
        for _ in 0..2 {
            let up = Action::Increment;
            perform(app.world_mut(), input, up, None).unwrap();
        }
        assert_eq!(focused(&app), Some(input));
        blur(&mut app);
        assert_eq!(changes(&app), [10.0, 11.0, 12.0]);
        assert_eq!(displayed_text(&app, input), "12");
    }

    #[test]
    fn a_drag_sets_the_resize_cursor_until_it_ends() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));
        let cursor_override =
            |app: &App| app.world().resource::<OverrideCursor>().0;

        drag(&mut app, root, 10.0);
        assert_eq!(
            cursor_override(&app),
            Some(SystemCursorIcon::EwResize)
        );

        drag_end(&mut app, root);
        assert_eq!(cursor_override(&app), None);
    }

    #[test]
    fn a_move_under_the_slop_changes_nothing() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));

        drag(&mut app, root, 2.0);

        assert!(changes(&app).is_empty());
    }

    #[test]
    fn a_click_enters_input_mode_where_a_drag_changes_nothing() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));
        let input = input_of(&app, root);

        click(&mut app, root);
        app.update();
        assert_eq!(focused(&app), Some(input));
        assert_eq!(cursor(&app, root), SystemCursorIcon::Text);
        assert_eq!(
            app.world().get::<Pickable>(input),
            Some(&Pickable::default())
        );

        drag(&mut app, root, 20.0);

        assert!(changes(&app).is_empty());
        assert_eq!(displayed_text(&app, input), "5");
    }

    #[test]
    fn a_click_ending_a_drag_stays_in_drag_mode() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));
        let input = input_of(&app, root);

        drag(&mut app, root, 20.0);
        click(&mut app, root);
        drag_end(&mut app, root);

        assert_ne!(focused(&app), Some(input));
        assert_eq!(level(&app), 25.0);
    }

    #[test]
    fn leaving_input_mode_goes_back_to_dragging() {
        let mut app = app();
        let root = field(&mut app, |f| f.step(1.0));

        click(&mut app, root);
        app.update();
        blur(&mut app);
        assert_eq!(cursor(&app, root), SystemCursorIcon::EwResize);

        drag(&mut app, root, 10.0);
        assert_eq!(level(&app), 15.0);
    }

    #[test]
    fn enter_reads_the_typed_number_and_clears_focus() {
        let mut app = app();
        let root = field(&mut app, |f| f);
        let input = input_of(&app, root);

        type_into(&mut app, input, "7.5");
        enter(&mut app);
        assert_eq!(changes(&app), [7.5]);
        assert_eq!(displayed_text(&app, input), "7.5");
        assert_eq!(focused(&app), None);
    }

    #[test]
    fn focus_leaving_reads_the_typed_number() {
        let mut app = app();
        let root = field(&mut app, |f| f);
        let input = input_of(&app, root);
        type_into(&mut app, input, "3");

        blur(&mut app);

        assert_eq!(changes(&app), [3.0]);
    }

    #[test]
    fn an_unparseable_entry_restores_the_previous_value() {
        let mut app = app();
        let root = field(&mut app, |f| f.precision(1));
        let input = input_of(&app, root);
        type_into(&mut app, input, "abc");

        enter(&mut app);

        assert!(changes(&app).is_empty());
        assert_eq!(displayed_text(&app, input), "5.0");

        type_into(&mut app, input, "nan");
        blur(&mut app);

        assert!(changes(&app).is_empty());
        assert_eq!(displayed_text(&app, input), "5.0");
    }

    #[test]
    fn enter_without_an_edit_leaves_a_rounded_display_alone() {
        let mut app = app();
        let root = field(&mut app, |f| f.precision(1));
        let input = input_of(&app, root);
        app.world_mut().resource_mut::<Level>().0 = 1.2345;
        app.update();
        focus(app.world_mut(), input);
        app.update();

        enter(&mut app);

        assert!(changes(&app).is_empty());
        assert_eq!(level(&app), 1.2345);
    }

    #[derive(Resource, Lenz)]
    struct Count<N>(N);

    /// A field of `start` that writes what it is handed back.
    fn typed_field<N: Number + Default>(
        app: &mut App,
        start: N,
        build: impl FnOnce(NumberField<N>) -> NumberField<N>,
    ) -> Entity {
        app.insert_resource(Count(start));
        let field =
            number_field(bind_resource(Count::<N>::cursor()._0()));
        mount::<Plain>(app.world_mut(), build(field))
    }

    fn count<N: Number>(app: &App) -> N {
        app.world().resource::<Count<N>>().0
    }

    #[test]
    fn an_integer_steps_by_one_and_shows_no_decimals() {
        let mut app = app();
        let root = typed_field(&mut app, 5_i32, |f| f.precision(3));
        let input = input_of(&app, root);
        assert_eq!(displayed_text(&app, input), "5");

        drag(&mut app, root, 7.0);
        assert_eq!(count::<i32>(&app), 12);
        assert_eq!(displayed_text(&app, input), "12");
    }

    #[test]
    fn a_typed_fraction_is_rounded_for_an_integer() {
        let mut app = app();
        let root = typed_field(&mut app, 5_usize, |f| f);
        let input = input_of(&app, root);

        type_into(&mut app, input, "7.6");
        enter(&mut app);

        assert_eq!(count::<usize>(&app), 8);
        assert_eq!(displayed_text(&app, input), "8");
    }

    #[test]
    fn an_integer_field_clamps_to_its_range() {
        let mut app = app();
        let root = typed_field(&mut app, 5_u64, |f| f.range(2, 9));
        let input = input_of(&app, root);

        drag(&mut app, root, 100.0);
        assert_eq!(count::<u64>(&app), 9);

        type_into(&mut app, input, "1");
        enter(&mut app);
        assert_eq!(count::<u64>(&app), 2);

        type_into(&mut app, input, "70");
        enter(&mut app);
        assert_eq!(count::<u64>(&app), 9);
    }

    #[test]
    fn a_single_float_shows_the_digits_it_was_given() {
        let mut app = app();
        let root = typed_field(&mut app, 0.1_f32, |f| f.step(0.1));
        let input = input_of(&app, root);
        assert_eq!(displayed_text(&app, input), "0.1");

        drag(&mut app, root, 3.0);
        assert!((count::<f32>(&app) - 0.4).abs() < 1e-6);
        assert_eq!(displayed_text(&app, input), "0.4");
    }
}
