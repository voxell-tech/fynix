//! A button showing the chosen option, opening a list of the others.
//!
//! The open and close behaviour is `bevy_ui_widgets`' menu: its
//! button toggles the popup, focus keeps it open, Escape and arrow
//! keys work on the rows. Showing and hiding the popup is
//! [`on_menu_event`].

use bevy::asset::Handle;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::query::Has;
use bevy::ecs::system::{Commands, Query, ResMut};
use bevy::ecs::world::World;
use bevy::image::Image;
use bevy::input_focus::tab_navigation::{NavAction, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::ui::{
    AlignItems, ComputedNode, Overflow, UiRect, percent, px,
};
use bevy::ui_widgets::popover::PopoverPlacement;
use bevy::ui_widgets::{
    MenuAction, MenuButton, MenuEvent, MenuFocusState,
};

use crate::accessibility::{
    AccessibleExt, Action, Role, describe, on_action,
    requested_option,
};
use crate::interact::InteractExt;
use crate::modifier::ModifierExt;
use crate::prop::{Binding, Prop, component, each};
use crate::shortcut::{CommandId, CommandList, shortcut_text};
use crate::tokens::{
    MotionTokens, SpacingTokens, SurfaceTokens, TextTokens, Tone,
};
use crate::views::foldable::Open;
use crate::views::frame::{Frame, FrameProps};
use crate::views::menu::{FocusOn, menu_item, menu_popup, slot};
use crate::views::popup::corners;
use crate::views::{
    button, frame, icon, label, menu_bar, row, tinted_icon,
};
use crate::{
    AnyView, Bevy, Cx, ScopedExt, Styled, View, ViewExt as _,
};

/// What runs with the index of a chosen option.
type Select = Box<dyn Fn(&mut World, usize) + Send + Sync>;

/// A control showing one of `options`, which opens a list to choose
/// another from. Its frame styles the control, not the list.
pub struct Dropdown {
    pub frame: Frame,
    options: Vec<String>,
    selected: Prop<usize>,
    placeholder: String,
    chevron: Handle<Image>,
    leading: Option<Handle<Image>>,
    display_labels: Option<Vec<String>>,
    on_select: Select,
}

/// A [`Dropdown`] over `options`, showing the one at `selected` and
/// ending in a dim `chevron` icon, drawn pointing up, that points
/// down while the list is shut. Choosing an option writes its index
/// to `selected`; showing it is up to what `selected` reads.
pub fn dropdown<S: Into<String>>(
    options: impl IntoIterator<Item = S>,
    selected: Binding<usize>,
    chevron: Handle<Image>,
) -> Dropdown {
    Dropdown {
        frame: Frame::unset(),
        options: options.into_iter().map(Into::into).collect(),
        selected: selected.value,
        placeholder: String::new(),
        chevron,
        leading: None,
        display_labels: None,
        on_select: selected.write,
    }
}

impl Dropdown {
    /// This, with `image` before the chosen option, as the icon of
    /// what is chosen (a mic before the mics).
    pub fn leading(mut self, image: Handle<Image>) -> Self {
        self.leading = Some(image);
        self
    }

    /// This, showing `display_labels[k]` on the control for option
    /// `k`, for option text too wide for the control ("Default
    /// (MacBook Pro Microphone)" in the list, the device on the
    /// control). An option with no display label shows its own text.
    pub fn display_labels(
        mut self,
        display_labels: Vec<String>,
    ) -> Self {
        self.display_labels = Some(display_labels);
        self
    }

    /// What the control shows while `selected` is past the last
    /// option, as for a dropdown that is a menu of actions with no
    /// choice to keep. Nothing when unset.
    pub fn placeholder(
        mut self,
        placeholder: impl Into<String>,
    ) -> Self {
        self.placeholder = placeholder.into();
        self
    }
}

impl FrameProps for Dropdown {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// On the root node of a button with a list: the button, which opens
/// the list.
#[derive(Component)]
pub(crate) struct Parts {
    button: Entity,
}

impl Parts {
    pub(crate) fn new(button: Entity) -> Self {
        Self { button }
    }
}

/// On the root node of a button with a list while the list is open:
/// where the focus starts in it.
#[derive(Component, Clone, Copy)]
struct InitialFocus(NavAction);

/// How wide a list is at least.
#[derive(Clone, Copy)]
pub(crate) enum ListWidth {
    /// As wide as the button that opens it.
    Button,
    Fixed(f32),
}

/// Describes the `button` that opens the list at `root` as a `role`,
/// with whether the list is open, and has it open and close it.
pub(crate) fn describe_opener<T: 'static>(
    cx: &mut Cx<'_, Bevy, T>,
    root: Entity,
    button: Entity,
    role: Role,
) {
    describe(cx.world, button, |described| {
        described.set_role(role);
        described.set_has_popup(accesskit::HasPopup::Menu);
    });
    cx.effect(
        button,
        component::<Open, _>(root, |open| open.is_some()).into(),
        |world, button, &is_open| {
            describe(world, button, |described| {
                described.set_expanded(is_open);
            });
        },
    );
    for (action, event) in [
        (Action::Expand, MenuAction::Open(NavAction::First)),
        (Action::Collapse, MenuAction::CloseAll),
    ] {
        on_action(
            cx.world,
            button,
            action,
            Box::new(move |world, button, _| {
                world.trigger(MenuEvent {
                    source: button,
                    action: event,
                });
                Ok(())
            }),
        );
    }
}

/// Has the `button` of the dropdown at `root` choose the option a
/// request for a new value names.
fn answer_choice(
    world: &mut World,
    root: Entity,
    button: Entity,
    options: Vec<String>,
) {
    on_action(
        world,
        button,
        Action::SetValue,
        Box::new(move |world, _, data| {
            let at = requested_option(data, &options)?;
            choose(world, root, at);
            Ok(())
        }),
    );
}

/// Closes the list of the button at `root`.
pub(crate) fn close(world: &mut World, root: Entity) {
    if let Ok(mut entity) = world.get_entity_mut(root) {
        entity.remove::<(Open, InitialFocus)>();
    }
}

/// The list of the button at `root`: the rows `rows` returns, built
/// against the root at the placements `positions` lists while it is
/// open, and despawned when it shuts. The root has [`Parts`], and
/// `button` is a
/// [`MenuButton`].
pub(crate) fn list<T>(
    root: Entity,
    button: Entity,
    width: ListWidth,
    positions: Vec<PopoverPlacement>,
    rows: impl Fn(&World) -> Vec<AnyView<Bevy, T>>
    + Clone
    + Send
    + Sync
    + 'static,
) -> impl View<Bevy, T>
where
    T: SurfaceTokens
        + SpacingTokens
        + MotionTokens
        + Send
        + Sync
        + 'static,
{
    each(
        component::<InitialFocus, _>(root, |open| {
            open.copied().into_iter().collect::<Vec<_>>()
        }),
        |_| (),
        move |open: &InitialFocus| {
            let rows = rows.clone();
            let positions = positions.clone();
            let nav = open.0;
            AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
                let rows = rows(cx.world);
                let min_width = match width {
                    ListWidth::Fixed(width) => width,
                    ListWidth::Button => cx
                        .world
                        .get::<ComputedNode>(button)
                        .map_or(0.0, |node| {
                            node.size().x
                                * node.inverse_scale_factor()
                        }),
                };
                // Built closed and focused by `focus_first`: the
                // menu plugin would close a list it finds open
                // before it has the focus.
                let node = cx.build(menu_popup(
                    rows,
                    px(min_width),
                    positions,
                    MenuFocusState::Closed,
                ));
                cx.world.entity_mut(node).insert(FocusOn(nav));
                node
            })
        },
    )
    .within(slot::<T>())
}

/// How far the up-pointing chevron turns while the list is shut, in
/// degrees, so it points down.
const CLOSED_ROTATION: f32 = 180.0;

/// On a dropdown's root node: what its options run when chosen.
#[derive(Component)]
struct OnSelect(Select);

/// The control's defaults, for its button alone.
fn control_defaults<T>(cx: &mut Cx<'_, Bevy, T>)
where
    T: SpacingTokens + 'static,
{
    cx.set::<Frame>(|frame, theme: &T| {
        frame
            .min_width(px(72.0))
            .max_width(px(160.0))
            .min_height(px(theme.row_height()))
            .padding(UiRect::axes(px(theme.gap()), px(0.0)))
            .overflow(Overflow::clip())
    });
}

impl<T> View<Bevy, T> for Dropdown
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
        let Self {
            frame: control,
            options,
            selected,
            placeholder,
            chevron,
            leading,
            display_labels,
            on_select,
        } = self;
        let root = cx.build(frame());
        let shown = {
            let options = options.clone();
            let display_labels = display_labels.unwrap_or_default();
            selected.map(move |at| {
                options
                    .get(at)
                    .map(|option| {
                        display_labels.get(at).unwrap_or(option)
                    })
                    .cloned()
                    .unwrap_or_else(|| placeholder.clone())
            })
        };
        let choices = options.clone();
        let rows = move |_: &World| {
            options
                .iter()
                .cloned()
                .enumerate()
                .map(|(at, text)| {
                    menu_item(label(text).wrap(false))
                        .on_activate(move |world| {
                            choose(world, root, at);
                        })
                        .boxed()
                })
                .collect::<Vec<_>>()
        };
        let end = icon(chevron)
            .tone(Tone::Dim)
            .size(cx.theme().small_size())
            .rotation(component::<Open, _>(root, |open| {
                if open.is_some() { 0.0 } else { CLOSED_ROTATION }
            }))
            .transition(T::interact);
        let leading = leading.map(|image| {
            let size = cx.theme().small_size() + 2.0;
            row((icon(image).size(size),)).shrink(0.0)
        });
        let button = cx.under(root, |cx| {
            let button = cx.scope(|cx| {
                cx.defaults(|cx| cx.root(control_defaults));
                // Words too long for the control are clipped at its
                // edge, so that the chevron keeps its place.
                let label_row = row((label(shown).wrap(false),))
                    .grow(1.0)
                    .min_width(px(0.0))
                    .overflow(Overflow::clip());
                let gap = if leading.is_some() { 8.0 } else { 0.0 };
                let mut parts = leading
                    .into_iter()
                    .map(|leading| leading.boxed())
                    .collect::<Vec<AnyView<Bevy, T>>>();
                parts.push(label_row.boxed());
                parts.push(row((end,)).shrink(0.0).boxed());
                let content = row(parts).gap(gap);
                let mut button = button(
                    content
                        .grow(1.0)
                        .min_width(px(0.0))
                        .align(AlignItems::Center),
                );
                button.frame = control;
                cx.build(button)
            });
            cx.world
                .entity_mut(button)
                .insert((MenuButton, TabIndex(0)));
            cx.build(list(
                root,
                button,
                ListWidth::Button,
                corners(LIST_GAP),
                rows,
            ));
            describe_opener(cx, root, button, Role::ComboBox);
            answer_choice(cx.world, root, button, choices);
            button
        });
        cx.world
            .entity_mut(root)
            .insert((Parts { button }, OnSelect(on_select)));
        root
    }
}

/// The space between a list and its button.
const LIST_GAP: f32 = 2.0;

/// Runs the handler of the dropdown at `root` with `at`, and closes
/// its popup.
fn choose(world: &mut World, root: Entity, at: usize) {
    let Some(OnSelect(select)) = world
        .get_entity_mut(root)
        .ok()
        .and_then(|mut entity| entity.take::<OnSelect>())
    else {
        return;
    };
    select(world, at);
    let Ok(mut entity) = world.get_entity_mut(root) else {
        return;
    };
    entity.insert(OnSelect(select));
    close(world, root);
}

const CHECK_MARK: &str = "\u{2713}";

/// One row of a [`menu_button`]'s list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    /// A row that runs the handler when chosen.
    Item(String),
    /// An [`Item`](Self::Item) with a dim note at its end, as the key
    /// it is bound to.
    Noted(String, String),
    /// An [`Item`](Self::Item) that is on or off, with a check mark
    /// at its end while it is on.
    Checked(String, bool),
    /// A heading over the rows after it. It is not chosen, and does
    /// not count in the index the handler receives.
    Section(String),
}

impl MenuEntry {
    /// A heading over the rows after it.
    pub fn section(text: impl Into<String>) -> Self {
        Self::Section(text.into())
    }

    /// The row of the command `id`: its label, and the key it is
    /// bound to when it has one. `None` for one not registered.
    pub fn command(world: &World, id: CommandId) -> Option<Self> {
        let label = world
            .get_resource::<CommandList>()?
            .get(id)?
            .label
            .to_string();
        Some(match shortcut_text(world, id) {
            Some(keys) => Self::Noted(label, keys),
            None => Self::Item(label),
        })
    }
}

impl From<&str> for MenuEntry {
    fn from(text: &str) -> Self {
        Self::Item(text.into())
    }
}

impl From<String> for MenuEntry {
    fn from(text: String) -> Self {
        Self::Item(text)
    }
}

/// What a [`MenuTitle`] shows on its button.
enum ButtonContent {
    Title(String),
    Icon(Handle<Image>),
}

/// A button that opens a list of actions, as a menu bar's titles do:
/// it shows its title, or an icon, never a choice, and has no
/// chevron. See [`menu_button`].
pub struct MenuTitle {
    pub frame: Frame,
    content: ButtonContent,
    entries: Vec<MenuEntry>,
    on_select: Select,
}

/// A [`MenuTitle`] showing `title`, opening a list of `entries`:
/// rows, and the headings between them, see [`MenuEntry`].
/// `on_select` runs with the index of the row chosen, among the rows.
pub fn menu_button<E: Into<MenuEntry>>(
    title: impl Into<String>,
    entries: impl IntoIterator<Item = E>,
    on_select: impl Fn(&mut World, usize) + Send + Sync + 'static,
) -> MenuTitle {
    MenuTitle {
        frame: Frame::unset(),
        content: ButtonContent::Title(title.into()),
        entries: entries.into_iter().map(Into::into).collect(),
        on_select: Box::new(on_select),
    }
}

impl MenuTitle {
    /// This, showing `image` instead of a title, as a
    /// [`tinted_icon`].
    pub fn icon(mut self, image: Handle<Image>) -> Self {
        self.content = ButtonContent::Icon(image);
        self
    }
}

impl FrameProps for MenuTitle {
    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }
}

/// A heading row: dim, small, on a faint surface, with nothing to
/// choose.
fn section_row<T>(text: String) -> AnyView<Bevy, T>
where
    T: TextTokens
        + SurfaceTokens
        + SpacingTokens
        + Send
        + Sync
        + 'static,
{
    AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
        let theme = cx.theme();
        let (fill, gap, radius, size) = (
            theme.fill(),
            theme.gap(),
            theme.menu_item_radius(),
            theme.small_size(),
        );
        cx.build(
            row((label(text.clone())
                .tone(Tone::Dim)
                .size(size)
                .wrap(false),))
            .width(percent(100.0))
            .align(AlignItems::Center)
            .padding(UiRect::axes(px(gap), px(gap / 2.0)))
            .radius(radius)
            .fill(fill),
        )
    })
}

impl<T> View<Bevy, T> for MenuTitle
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
        let Self {
            frame: control,
            content,
            entries,
            on_select,
        } = self;
        let root = cx.build(frame().height(percent(100.0)));
        let rows = move |_: &World| {
            let mut next_index = 0;
            entries
                .iter()
                .cloned()
                .map(|entry| match entry {
                    MenuEntry::Item(text) => {
                        let at = next_index;
                        next_index += 1;
                        menu_item(label(text).wrap(false))
                            .on_activate(move |world| {
                                choose(world, root, at);
                            })
                            .boxed()
                    }
                    MenuEntry::Noted(text, note) => {
                        let at = next_index;
                        next_index += 1;
                        let (name, keys) =
                            (text.clone(), note.clone());
                        menu_item(
                            row((
                                label(text).wrap(false).grown(1.0),
                                label(note)
                                    .wrap(false)
                                    .tone(Tone::Dim),
                            ))
                            .grow(1.0)
                            .align(AlignItems::Center),
                        )
                        .on_activate(move |world| {
                            choose(world, root, at);
                        })
                        .describing(move |described| {
                            described.set_label(name);
                            described.set_keyboard_shortcut(keys);
                        })
                        .boxed()
                    }
                    MenuEntry::Checked(text, is_on) => {
                        let at = next_index;
                        next_index += 1;
                        let name = text.clone();
                        let mark =
                            if is_on { CHECK_MARK } else { "" };
                        menu_item(
                            row((
                                label(text).wrap(false).grown(1.0),
                                label(mark).wrap(false),
                            ))
                            .grow(1.0)
                            .align(AlignItems::Center),
                        )
                        .on_activate(move |world| {
                            choose(world, root, at);
                        })
                        .describing(move |described| {
                            described
                                .set_role(Role::MenuItemCheckBox);
                            described.set_label(name);
                            described.set_toggled(is_on.into());
                        })
                        .boxed()
                    }
                    MenuEntry::Section(text) => {
                        section_row::<T>(text)
                    }
                })
                .collect::<Vec<_>>()
        };
        let button = cx.under(root, |cx| {
            let button = match content {
                ButtonContent::Title(title) => {
                    let mut button = button(label(title).wrap(false));
                    button.frame = control;
                    cx.build(button.rules(menu_bar))
                }
                ButtonContent::Icon(image) => {
                    let mut button = tinted_icon(image);
                    button.frame = control;
                    cx.build(button)
                }
            };
            cx.world
                .entity_mut(button)
                .insert((MenuButton, TabIndex(0)));
            let width = ListWidth::Fixed(cx.theme().menu_min_width());
            cx.build(list(
                root,
                button,
                width,
                corners(LIST_GAP),
                rows,
            ));
            describe_opener(cx, root, button, Role::Button);
            button
        });
        cx.world
            .entity_mut(root)
            .insert((Parts { button }, OnSelect(on_select)));
        root
    }
}

/// Opens and shuts the dropdown a [`MenuEvent`] bubbles up to, by
/// inserting or removing [`Open`] on it.
pub(crate) fn on_menu_event(
    mut event: On<MenuEvent>,
    dropdowns: Query<(&Parts, Has<Open>)>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let root = event.event_target();
    let Ok((parts, is_open)) = dropdowns.get(root) else {
        return;
    };
    let opens = match event.action {
        MenuAction::Open(nav) => Some(Some(nav)),
        MenuAction::Toggle => {
            Some((!is_open).then_some(NavAction::First))
        }
        MenuAction::CloseAll => Some(None),
        MenuAction::FocusRoot => None,
    };
    match opens {
        Some(Some(nav)) => {
            commands.entity(root).insert((Open, InitialFocus(nav)));
        }
        Some(None) => {
            commands.entity(root).remove::<(Open, InitialFocus)>();
        }
        None => focus.set(parts.button, FocusCause::Navigated),
    }
    event.propagate(false);
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::relationship::RelationshipTarget;
    use bevy::ecs::resource::Resource;
    use bevy::input::keyboard::{Key, KeyCode};
    use bevy::input_focus::InputFocusPlugin;
    use bevy::input_focus::pointer_focus::PointerFocusPlugin;
    use bevy::math::Vec2;
    use bevy::picking::pointer::PointerButton;
    use bevy::ui::widget::{ImageNode, Text};
    use bevy::ui::{Node, UiTransform};
    use bevy::ui_widgets::{Activate, MenuPlugin, MenuPopup};
    use bevy::window::{PrimaryWindow, Window};
    use lenz::Lenz;

    use super::*;
    use crate::tests::{self, Plain};
    use crate::{bind_resource, mount};

    /// The index the dropdown was last set to show.
    #[derive(Resource, Lenz)]
    struct Chosen(usize);

    fn app() -> App {
        let mut app = tests::app();
        app.add_plugins(MenuPlugin).insert_resource(Chosen(1));
        app
    }

    fn mount_dropdown(app: &mut App) -> Entity {
        mount::<Plain>(
            app.world_mut(),
            dropdown(
                ["Linear", "Ease in", "Ease out"],
                bind_resource(Chosen::cursor()._0()),
                Handle::default(),
            ),
        )
    }

    /// The button of the dropdown at `root`, and `root` again for
    /// queries on its list.
    fn parts(app: &App, root: Entity) -> (Entity, Entity) {
        (app.world().get::<Parts>(root).unwrap().button, root)
    }

    /// The list the dropdown at `root` built last, while it has one.
    fn list(app: &App, root: Entity) -> Option<Entity> {
        let mut found = None;
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if app.world().get::<MenuPopup>(node).is_some() {
                found = Some(node);
            }
            stack.extend(children(app, node).into_iter().rev());
        }
        found
    }

    fn rows(app: &App, root: Entity) -> Vec<Entity> {
        children(app, list(app, root).expect("an open list"))
    }

    fn text(app: &App, node: Entity) -> &str {
        &app.world().get::<Text>(node).expect("a label").0
    }

    fn children(app: &App, node: Entity) -> Vec<Entity> {
        app.world()
            .get::<Children>(node)
            .map(|kids| kids.iter().collect())
            .unwrap_or_default()
    }

    /// The text of the label in the control.
    fn shown(app: &App, root: Entity) -> String {
        let (button, _) = parts(app, root);
        let content = children(app, button)[0];
        // The words are in a box of their own, which clips them.
        let words = children(app, content)[0];
        text(app, children(app, words)[0]).to_string()
    }

    fn is_closed(app: &App, root: Entity) -> bool {
        app.world().get::<Open>(root).is_none()
    }

    #[test]
    fn it_starts_closed_showing_the_selected_option() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (_, popup) = parts(&app, root);

        assert_eq!(shown(&app, root), "Ease in");
        assert!(is_closed(&app, popup));
        assert_eq!(list(&app, root), None);
    }

    #[test]
    fn its_list_has_a_row_per_option() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);
        open(&mut app, button);

        let rows = rows(&app, popup)
            .into_iter()
            .map(|row| text(&app, children(&app, row)[0]).to_string())
            .collect::<Vec<_>>();
        assert_eq!(rows, ["Linear", "Ease in", "Ease out"]);
    }

    #[test]
    fn activating_the_button_opens_the_list_and_again_closes_it() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);

        open(&mut app, button);
        assert!(!is_closed(&app, popup));
        // The menu plugin focuses the first row once it is open.
        assert_eq!(
            app.world()
                .get::<MenuFocusState>(list(&app, root).unwrap()),
            Some(&MenuFocusState::Open)
        );
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(rows(&app, popup)[0])
        );

        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert!(is_closed(&app, popup));
    }

    #[test]
    fn selecting_a_row_calls_the_handler_and_closes_the_list() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);
        app.world_mut().trigger(Activate { entity: button });
        app.update();

        let third = rows(&app, popup)[2];
        app.world_mut().trigger(Activate { entity: third });
        app.update();

        assert_eq!(app.world().resource::<Chosen>().0, 2);
        assert!(is_closed(&app, popup));
    }

    #[test]
    fn a_selection_past_the_options_shows_the_placeholder() {
        let mut app = app();
        let root = mount::<Plain>(
            app.world_mut(),
            dropdown(
                ["a", "b"],
                bind_resource(Chosen::cursor()._0()),
                Handle::default(),
            )
            .placeholder("Pick one"),
        );
        app.world_mut().resource_mut::<Chosen>().0 = 2;
        app.update();
        assert_eq!(shown(&app, root), "Pick one");

        app.world_mut().resource_mut::<Chosen>().0 = 0;
        app.update();
        assert_eq!(shown(&app, root), "a");
    }

    #[test]
    fn a_menu_button_shows_its_title_and_runs_an_entry() {
        let mut app = app();
        let root = mount::<Plain>(
            app.world_mut(),
            menu_button("File", ["New", "Open"], |world, at| {
                world.resource_mut::<Chosen>().0 = at;
            }),
        );
        let (button, popup) = parts(&app, root);
        assert_eq!(text(&app, children(&app, button)[0]), "File");
        assert!(is_closed(&app, popup));

        open(&mut app, button);
        assert!(!is_closed(&app, popup));
        let open_row = rows(&app, popup)[1];
        app.world_mut().trigger(Activate { entity: open_row });
        app.update();
        assert_eq!(app.world().resource::<Chosen>().0, 1);
        assert!(is_closed(&app, popup), "choosing shuts the list");
    }

    #[test]
    fn sections_head_the_rows_and_do_not_count_in_the_index() {
        let mut app = app();
        let entries = [
            MenuEntry::section("Cameras"),
            "Camera 2d".into(),
            "Camera 3d".into(),
            MenuEntry::section("Lighting"),
            "Point Light".into(),
        ];
        let root = mount::<Plain>(
            app.world_mut(),
            menu_button("Add", entries, |world, at| {
                world.resource_mut::<Chosen>().0 = at;
            })
            .icon(Handle::default()),
        );
        let (button, popup) = parts(&app, root);

        open(&mut app, button);
        let rows = rows(&app, popup);
        assert_eq!(rows.len(), 5);
        fn first_text(app: &App, node: Entity) -> Option<String> {
            if let Some(text) = app.world().get::<Text>(node) {
                return Some(text.0.clone());
            }
            children(app, node)
                .into_iter()
                .find_map(|child| first_text(app, child))
        }
        assert_eq!(
            first_text(&app, rows[0]).as_deref(),
            Some("Cameras")
        );
        assert_eq!(
            first_text(&app, rows[3]).as_deref(),
            Some("Lighting")
        );

        app.world_mut().trigger(Activate { entity: rows[4] });
        app.update();
        assert_eq!(
            app.world().resource::<Chosen>().0,
            2,
            "the third row, not the fifth entry"
        );
    }

    fn open(app: &mut App, button: Entity) {
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        app.update();
    }

    /// Whether the chevron points down. At rest half a turn is the
    /// image flipped, with no turn on the node.
    fn down(app: &App, root: Entity) -> bool {
        let (button, _) = parts(app, root);
        let content = children(app, button)[0];
        // It keeps its width in a box of its own.
        let chevron = children(app, children(app, content)[1])[0];
        let rotation = app
            .world()
            .get::<UiTransform>(chevron)
            .expect("an icon")
            .rotation;
        let image =
            app.world().get::<ImageNode>(chevron).expect("an image");
        assert_eq!(
            rotation,
            bevy::math::Rot2::IDENTITY,
            "a turned node at rest"
        );
        image.flip_y
    }

    #[test]
    fn the_chevron_rotates_with_the_list() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, _) = parts(&app, root);
        assert!(down(&app, root), "pointing down while shut");

        open(&mut app, button);
        for _ in 0..4 {
            app.update();
        }
        assert!(!down(&app, root), "up while open");

        open(&mut app, button);
        for _ in 0..4 {
            app.update();
        }
        assert!(down(&app, root));
    }

    #[test]
    fn a_press_elsewhere_closes_the_list() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);
        open(&mut app, button);
        assert!(!is_closed(&app, popup));
        let other = app.world_mut().spawn(Node::default()).id();

        tests::pointer_press(
            &mut app,
            other,
            PointerButton::Primary,
            Vec2::ONE,
        );
        app.update();

        assert!(is_closed(&app, popup));
        assert!(app.world().get::<Open>(root).is_none());
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
    }

    #[test]
    fn a_press_inside_the_list_or_on_its_button_does_not_close_it() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);
        open(&mut app, button);

        let row = rows(&app, popup)[1];
        tests::pointer_press(
            &mut app,
            row,
            PointerButton::Primary,
            Vec2::ONE,
        );
        app.update();
        assert!(!is_closed(&app, popup));

        // The button's own toggle shuts it, once.
        tests::pointer_press(
            &mut app,
            button,
            PointerButton::Primary,
            Vec2::ONE,
        );
        app.update();
        assert!(!is_closed(&app, popup));
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert!(is_closed(&app, popup));
    }

    /// As `DefaultPlugins` configures it, a press moves the focus to
    /// what is pressed.
    fn focusing_app() -> App {
        let mut app = app();
        app.add_plugins((InputFocusPlugin, PointerFocusPlugin));
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        app
    }

    #[test]
    fn a_press_that_moves_the_focus_closes_the_list_once() {
        let mut app = focusing_app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);
        open(&mut app, button);

        let row = rows(&app, popup)[1];
        tests::pointer_press(
            &mut app,
            row,
            PointerButton::Primary,
            Vec2::ONE,
        );
        app.update();
        assert!(!is_closed(&app, popup));
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(row)
        );

        // The press on the button and its activation shut the list,
        // and it stays shut.
        tests::pointer_press(
            &mut app,
            button,
            PointerButton::Primary,
            Vec2::ONE,
        );
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        app.update();
        assert!(is_closed(&app, popup));

        open(&mut app, button);
        let other = app.world_mut().spawn(Node::default()).id();
        tests::pointer_press(
            &mut app,
            other,
            PointerButton::Primary,
            Vec2::ONE,
        );
        app.update();
        app.update();
        assert!(is_closed(&app, popup));
    }

    #[test]
    fn escape_on_a_row_closes_the_list_and_refocuses_the_button() {
        let mut app = app();
        let root = mount_dropdown(&mut app);
        let (button, popup) = parts(&app, root);
        open(&mut app, button);
        tests::keyboard(&mut app);
        app.update();

        tests::key_down(&mut app, KeyCode::Escape, Key::Escape);
        app.update();

        assert!(is_closed(&app, popup));
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(button)
        );
    }
}
