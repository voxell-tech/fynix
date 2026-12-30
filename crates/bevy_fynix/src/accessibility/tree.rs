//! The tree of the controls and texts shown.

use accesskit::{Action, Live, NodeId, Role, Toggled};
use bevy::a11y::AccessibilityNode;
use bevy::camera::Camera;
use bevy::camera::visibility::Visibility;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::query::{With, Without};
use bevy::ecs::world::{EntityRef, World};
use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::math::{Rect, Vec2};
use bevy::text::{EditableText, TextSpan};
use bevy::ui::widget::Text;
use bevy::ui::{
    CalculatedClip, ComputedNode, ComputedUiTargetCamera, Display,
    InteractionDisabled, Node, UiGlobalTransform, UiScale,
};

use super::perform::answers;
use super::publish::Published;
use super::{ActionHandlers, LabelledBy, ShownOnHover};
use crate::leave::Leaving;
use crate::views::{RichField, Unit, VirtualList};

/// A control, a group of them, or a text, as [`read`] returns it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Accessible {
    pub node: Entity,
    /// [`Role::Label`] for a text that belongs to no control.
    pub role: Role,
    /// What it is called: the name it was given, or its text. Empty
    /// when it has neither.
    pub name: String,
    /// More on what it does, from its description or its label's.
    pub description: Option<String>,
    /// What it contains or is set to.
    pub value: Option<String>,
    /// Whether it is on, for what can be.
    pub toggled: Option<Toggled>,
    /// Whether it is the selected one, for what can be.
    pub selected: Option<bool>,
    /// How deep in its tree or table of contents it is, from 1.
    pub level: Option<usize>,
    /// Whether what it opens is open, for what opens something.
    pub expanded: Option<bool>,
    pub is_disabled: bool,
    pub is_focused: bool,
    /// Whether it changes all the time by itself, as a clock does:
    /// what it says is no news. It is what [`accesskit::Live::Off`]
    /// is for, and what is in such a control is like it.
    pub is_ticking: bool,
    /// The keys that do the same.
    pub shortcut: Option<String>,
    /// Where it is in its window, in the logical pixels a pointer's
    /// position is in, whatever the [`UiScale`] is.
    pub rect: Rect,
    /// Whether any of it shows, as what is scrolled out of its list
    /// does not.
    pub is_in_view: bool,
    /// What [`perform`](super::perform()) can do with it.
    pub actions: Vec<Action>,
    pub children: Vec<Self>,
}

impl Accessible {
    /// A part with nothing but a role and a name, in view at no size,
    /// for a tree that lists more than [`read`] finds.
    pub fn new(
        node: Entity,
        role: Role,
        name: impl Into<String>,
    ) -> Self {
        Self {
            node,
            role,
            name: name.into(),
            description: None,
            value: None,
            toggled: None,
            selected: None,
            level: None,
            expanded: None,
            is_disabled: false,
            is_focused: false,
            is_ticking: false,
            shortcut: None,
            rect: Rect::default(),
            is_in_view: true,
            actions: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Whether its name is all it says.
    pub(super) fn is_text(&self) -> bool {
        self.role == Role::Label
            && self.actions.is_empty()
            && self.value.is_none()
    }

    /// Whether it does anything besides scroll into view.
    pub fn is_control(&self) -> bool {
        self.actions
            .iter()
            .any(|&action| action != Action::ScrollIntoView)
    }
}

/// The controls and texts shown, in the order they are laid out.
pub fn read(world: &mut World) -> Vec<Accessible> {
    let mut roots = world
        .query_filtered::<Entity, (With<Node>, Without<ChildOf>)>()
        .iter(world)
        .collect::<Vec<_>>();
    // Entities do not sort by their indices.
    roots.sort_unstable_by_key(|root| root.index_u32());
    read_all(world, roots, true, Labels::Followed)
}

/// The controls and texts shown at `node` and under it.
pub fn read_under(world: &World, node: Entity) -> Vec<Accessible> {
    let parent = world.get::<ChildOf>(node).map(ChildOf::parent);
    let is_visible =
        parent.map_or(Some(true), |up| visibility(world, up));
    is_visible.map_or_else(Vec::new, |is_visible| {
        read_all(world, [node], is_visible, Labels::Followed)
    })
}

/// Whether a control is called what the nodes that label it say.
///
/// While such a node is read, the labels in it are not followed: it
/// may contain the control, or be labelled by it.
#[derive(Clone, Copy)]
enum Labels {
    Followed,
    Ignored,
}

fn read_all(
    world: &World,
    nodes: impl IntoIterator<Item = Entity>,
    is_visible: bool,
    labels: Labels,
) -> Vec<Accessible> {
    let mut found = Vec::new();
    for node in nodes {
        visit(world, node, is_visible, labels, &mut found);
    }
    finish(world, &mut found);
    found
}

/// Drops each text that is the name of a control beside it, which
/// says it already, and has a field that is called nothing called
/// what its placeholder says.
fn finish(world: &World, tree: &mut Vec<Accessible>) {
    let labels = tree
        .iter()
        .flat_map(|part| label_nodes(world, part.node))
        .collect::<Vec<_>>();
    tree.retain(|part| {
        !part.is_text() || !labels.contains(&part.node)
    });
    for part in tree {
        if part.name.is_empty()
            && let Some(described) =
                world.get::<AccessibilityNode>(part.node)
            && let Some(placeholder) = described.placeholder()
        {
            part.name = placeholder.into();
        }
        finish(world, &mut part.children);
    }
}

/// The nodes that say what `node` is called.
fn label_nodes(world: &World, node: Entity) -> Vec<Entity> {
    world
        .get::<AccessibilityNode>(node)
        .into_iter()
        .flat_map(|described| described.labelled_by())
        .filter_map(|&id| entity_of(id))
        .chain(
            world
                .get::<LabelledBy>(node)
                .into_iter()
                .flat_map(|labels| labels.0.iter().copied()),
        )
        .collect()
}

fn visit(
    world: &World,
    entity: Entity,
    is_visible: bool,
    labels: Labels,
    found: &mut Vec<Accessible>,
) {
    let Ok(node) = world.get_entity(entity) else {
        return;
    };
    if is_out_of_layout(&node) {
        return;
    }
    let is_visible = is_shown(&node).unwrap_or(is_visible);
    let mut children = Vec::new();
    for &child in node.get::<Children>().into_iter().flatten() {
        visit(world, child, is_visible, labels, &mut children);
    }
    if !is_visible {
        found.append(&mut children);
        return;
    }
    let start = found.len();
    let described = node
        .get::<AccessibilityNode>()
        .map(|described| &described.0)
        .filter(|described| says_anything(&node, described));
    match described {
        Some(described) => {
            build(world, &node, described, labels, children, found);
        }
        None => {
            if let Some(text) = own_text(world, &node) {
                found.push(leaf(world, &node, text));
            }
            found.append(&mut children);
        }
    }
    let is_ticking = node
        .get::<AccessibilityNode>()
        .is_some_and(|described| described.live() == Some(Live::Off));
    if is_ticking {
        found[start..].iter_mut().for_each(tick);
    }
}

fn tick(part: &mut Accessible) {
    part.is_ticking = true;
    part.children.iter_mut().for_each(tick);
}

/// Whether `node` takes no part in the interface, with what is under
/// it.
fn is_out_of_layout(node: &EntityRef) -> bool {
    node.contains::<Leaving>()
        || node
            .get::<Node>()
            .is_some_and(|node| node.display == Display::None)
        || node
            .get::<AccessibilityNode>()
            .is_some_and(|described| described.is_hidden())
}

/// Whether `node` is shown where it is. `None` when it takes no part
/// in the interface.
pub(super) fn visibility(
    world: &World,
    node: Entity,
) -> Option<bool> {
    let mut shown = None;
    let mut next = Some(node);
    while let Some(node) = next {
        let node = world.get_entity(node).ok()?;
        if is_out_of_layout(&node) {
            return None;
        }
        shown = shown.or_else(|| is_shown(&node));
        next = node.get::<ChildOf>().map(ChildOf::parent);
    }
    Some(shown.unwrap_or(true))
}

/// Whether `node` is shown, unless that depends on what it is in.
fn is_shown(node: &EntityRef) -> Option<bool> {
    match node.get::<Visibility>() {
        Some(Visibility::Visible) => Some(true),
        Some(Visibility::Hidden)
            if !node.contains::<ShownOnHover>() =>
        {
            Some(false)
        }
        _ => None,
    }
}

fn says_anything(
    node: &EntityRef,
    described: &accesskit::Node,
) -> bool {
    given_role(node, described)
        .is_some_and(|role| role != Role::Image)
        || described.label().is_some()
        || !described.labelled_by().is_empty()
        || node.contains::<LabelledBy>()
        || node.contains::<ActionHandlers>()
        || is_given_action(node, Action::Click)
}

/// Whether `part` floats over what opened it.
fn is_popup(part: &Accessible) -> bool {
    matches!(
        part.role,
        Role::Menu
            | Role::MenuListPopup
            | Role::Dialog
            | Role::Tooltip
    )
}

/// Whether what a control of this role contains is what it is
/// called.
fn is_named_by_content(role: Role) -> bool {
    matches!(
        role,
        Role::Label
            | Role::Button
            | Role::DefaultButton
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Link
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::ListBoxOption
            | Role::ListItem
            | Role::Tab
            | Role::TreeItem
            | Role::Heading
            | Role::Tooltip
            | Role::Cell
            | Role::DisclosureTriangle
            | Role::Status
    )
}

fn build(
    world: &World,
    node: &EntityRef,
    described: &accesskit::Node,
    labels: Labels,
    mut children: Vec<Accessible>,
    found: &mut Vec<Accessible>,
) {
    let entity = node.id();
    let label_nodes = match labels {
        Labels::Followed => label_nodes(world, entity),
        Labels::Ignored => Vec::new(),
    };
    let mut name = given_name(node, described)
        .or_else(|| {
            let texts = label_nodes
                .iter()
                .map(|&label| text_under(world, label))
                .collect::<Vec<_>>();
            non_empty(texts.join(" "))
        })
        .unwrap_or_default();
    let role = given_role(node, described).unwrap_or({
        if node.contains::<EditableText>() {
            Role::TextInput
        } else if is_given_action(node, Action::Click) {
            Role::Button
        } else {
            Role::Group
        }
    });
    let mut value = value(node, described);
    let is_field = matches!(
        role,
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::PasswordInput
            | Role::SpinButton
    );
    if is_field {
        children.clear();
    }
    let shortcut = described.keyboard_shortcut();
    children.retain(|child| {
        !child.is_text()
            || !(label_nodes.contains(&child.node)
                || child.name == name
                || Some(child.name.as_str()) == shortcut)
    });
    // The texts directly in a control are its name, or what it is set
    // to.
    let is_row_of_texts = role == Role::Group
        && is_given_action(node, Action::ShowContextMenu)
        && children.iter().all(Accessible::is_text);
    let takes_name = name.is_empty()
        && (is_named_by_content(role) || is_row_of_texts);
    let takes_value = value.is_none() && role == Role::ComboBox;
    let own_text = own_text(world, node)
        .filter(|_| !node.contains::<EditableText>());
    if takes_name || takes_value {
        let mut texts = Vec::from_iter(own_text);
        children.retain(|child| {
            if child.is_text() {
                texts.push(child.name.clone());
            }
            !child.is_text()
        });
        let texts = texts.join(" ");
        if takes_name {
            name = texts;
        } else {
            value = non_empty(texts);
        }
    } else if value.is_none() {
        value = own_text.filter(|text| *text != name);
    }

    // A control without words is called what its tooltip says, and
    // the tooltip of a name is about what is called that.
    let mut description = described
        .description()
        .or_else(|| {
            label_nodes
                .iter()
                .find_map(|&label| description_under(world, label))
        })
        .and_then(|text| non_empty(text.to_string()))
        .filter(|text| *text != name);
    if name.is_empty()
        && role != Role::Group
        && let Some(text) = description.take()
    {
        name = text;
    }

    let actions = actions(node);
    let is_group = role == Role::Group && actions.is_empty();
    if is_group {
        // A frame around one control, and what it opens, says what
        // the control is.
        let mut controls = children
            .iter_mut()
            .filter(|child| !child.is_text() && !is_popup(child));
        if let (Some(only), None) = (controls.next(), controls.next())
            && (only.name.is_empty() || only.name == name)
        {
            only.name = name;
            only.description =
                only.description.take().or(description);
            found.append(&mut children);
            return;
        }
        if name.is_empty() {
            found.append(&mut children);
            return;
        }
        // Of several, the one without a name is what the frame is
        // about, such as a field beside the button that fills it.
        let mut nameless = children.iter_mut().filter(|child| {
            child.is_control() && child.name.is_empty()
        });
        if let (Some(only), None) = (nameless.next(), nameless.next())
        {
            only.name.clone_from(&name);
        }
    }
    let (rect, is_in_view) = place(world, node);
    found.push(Accessible {
        node: entity,
        role,
        name,
        description,
        value,
        toggled: described.toggled(),
        selected: described.is_selected(),
        level: described.level(),
        expanded: described.is_expanded(),
        is_disabled: is_disabled(node),
        is_focused: is_focused(world, entity),
        is_ticking: false,
        shortcut: shortcut.map(str::to_string),
        rect,
        is_in_view,
        actions,
        children,
    });
}

/// A text that belongs to no control.
fn leaf(world: &World, node: &EntityRef, text: String) -> Accessible {
    let (rect, is_in_view) = place(world, node);
    let mut leaf = Accessible::new(node.id(), Role::Label, "");
    if node.contains::<EditableText>() {
        leaf.role = Role::TextInput;
        leaf.value = Some(text);
        leaf.actions = actions(node);
    } else {
        leaf.name = text;
    }
    Accessible {
        is_focused: is_focused(world, node.id()),
        rect,
        is_in_view,
        ..leaf
    }
}

fn is_focused(world: &World, node: Entity) -> bool {
    world
        .get_resource::<InputFocus>()
        .is_some_and(|focus| focus.get() == Some(node))
}

pub(super) fn is_disabled(node: &EntityRef) -> bool {
    node.contains::<InteractionDisabled>()
        || node
            .get::<AccessibilityNode>()
            .is_some_and(|described| described.is_disabled())
}

/// The role a control was given, and not one published from what it
/// is read as. A container has none.
pub(super) fn given_role(
    node: &EntityRef,
    described: &accesskit::Node,
) -> Option<Role> {
    let published =
        node.get::<Published>().and_then(|published| published.role);
    let role = described.role();
    let is_given =
        !matches!(role, Role::GenericContainer | Role::Unknown)
            && Some(role) != published;
    is_given.then_some(role)
}

/// The name a control was given, and not one published from what it
/// contains.
pub(super) fn given_name(
    node: &EntityRef,
    described: &accesskit::Node,
) -> Option<String> {
    let label = described.label()?;
    let is_published =
        node.get::<Published>().is_some_and(|published| {
            published.name.as_deref() == Some(label)
        });
    (!is_published)
        .then(|| non_empty(label.to_string()))
        .flatten()
}

/// The value a control was given as a text, and not one published
/// from what it contains.
pub(super) fn given_value<'a>(
    node: &EntityRef,
    described: &'a accesskit::Node,
) -> Option<&'a str> {
    let published = node
        .get::<Published>()
        .and_then(|published| published.value.as_deref());
    described.value().filter(|value| Some(*value) != published)
}

fn non_empty(text: String) -> Option<String> {
    (!text.trim().is_empty()).then(|| text.trim().to_string())
}

fn value(
    node: &EntityRef,
    described: &accesskit::Node,
) -> Option<String> {
    if let Some(field) = node.get::<EditableText>() {
        let mut text = field.value().to_string();
        if described.role() == Role::PasswordInput {
            return Some("\u{2022}".repeat(text.chars().count()));
        }
        if let Some(Unit(unit)) = node.get::<Unit>() {
            text.push(' ');
            text.push_str(unit);
        }
        return Some(text);
    }
    if let Some(field) = node.get::<RichField>() {
        return Some(field.copy_text());
    }
    if let Some(list) = node.get::<VirtualList>()
        && let Some(rows) = list.spawned()
        && rows.clone().count() < list.count()
    {
        let (first, last) = (rows.start() + 1, rows.end() + 1);
        return Some(format!(
            "rows {first} to {last} of {}, scroll for the others",
            list.count()
        ));
    }
    given_value(node, described)
        .map(str::to_string)
        .or_else(|| described.numeric_value().map(number))
}

/// `value` with as many decimals as say anything.
fn number(value: f64) -> String {
    // What was an `f32` is not written with an `f64`'s decimals.
    let short = value as f32;
    if (f64::from(short) - value).abs() < 1e-6 {
        short.to_string()
    } else {
        value.to_string()
    }
}

/// The text `node` itself draws.
fn own_text(world: &World, node: &EntityRef) -> Option<String> {
    if let Some(field) = node.get::<EditableText>() {
        return Some(field.value().to_string());
    }
    let mut text = node.get::<Text>()?.0.clone();
    for &child in node.get::<Children>().into_iter().flatten() {
        if let Some(span) = world.get::<TextSpan>(child) {
            text.push_str(&span.0);
        }
    }
    non_empty(text)
}

/// The texts drawn at `node` and under it, or what the control there
/// is called.
fn text_under(world: &World, node: Entity) -> String {
    fn collect(tree: Vec<Accessible>, texts: &mut Vec<String>) {
        for part in tree {
            if part.role == Role::Label {
                texts.push(part.name);
            } else {
                collect(part.children, texts);
            }
        }
    }
    let mut tree = read_all(world, [node], true, Labels::Ignored);
    if let [only] = &mut tree[..]
        && !only.name.is_empty()
    {
        return core::mem::take(&mut only.name);
    }
    let mut texts = Vec::new();
    collect(tree, &mut texts);
    texts.join(" ")
}

/// The first description at `node` or under it.
fn description_under(world: &World, node: Entity) -> Option<&str> {
    world
        .get::<AccessibilityNode>(node)
        .and_then(|described| described.description())
        .or_else(|| {
            world
                .get::<Children>(node)
                .into_iter()
                .flatten()
                .find_map(|&child| description_under(world, child))
        })
}

/// Whether the description of `node` has `action` itself, and not
/// because it was published.
pub(super) fn is_given_action(
    node: &EntityRef,
    action: Action,
) -> bool {
    node.get::<AccessibilityNode>()
        .is_some_and(|described| described.supports_action(action))
        && !node.get::<Published>().is_some_and(|published| {
            published.actions.contains(&action)
        })
}

/// Every action [`perform`](super::perform()) answers for `node`,
/// besides the one that scrolls it into view.
pub(super) fn actions(node: &EntityRef) -> Vec<Action> {
    let handled = node
        .get::<ActionHandlers>()
        .into_iter()
        .flat_map(|handlers| &handlers.0)
        .map(|answer| answer.action);
    let mut actions = Vec::new();
    for action in [
        Action::Click,
        Action::Focus,
        Action::Expand,
        Action::Collapse,
        Action::SetValue,
        Action::Increment,
        Action::Decrement,
        Action::ScrollUp,
        Action::ScrollDown,
        Action::ScrollLeft,
        Action::ScrollRight,
        Action::ShowContextMenu,
    ]
    .into_iter()
    .chain(handled)
    {
        if action != Action::ScrollIntoView
            && answers(node, action)
            && !actions.contains(&action)
        {
            actions.push(action);
        }
    }
    actions
}

/// Whether `node` takes the focus.
pub(super) fn is_focusable(node: &EntityRef) -> bool {
    node.contains::<TabIndex>() || node.contains::<EditableText>()
}

/// Where `node` is in its window, in logical pixels, and whether any
/// of it is in view. What has not been laid out is taken to be.
fn place(world: &World, node: &EntityRef) -> (Rect, bool) {
    let (Some(computed), Some(transform)) =
        (node.get::<ComputedNode>(), node.get::<UiGlobalTransform>())
    else {
        return (Rect::default(), true);
    };
    // The scale of a node is that of the window and the interface.
    let ui_scale =
        world.get_resource::<UiScale>().map_or(1.0, |scale| scale.0);
    let scale = computed.inverse_scale_factor() * ui_scale;
    let centre = transform.affine().translation;
    let size = computed.size();
    // A node is laid out in the viewport of its camera.
    let origin = node
        .get::<ComputedUiTargetCamera>()
        .and_then(ComputedUiTargetCamera::get)
        .and_then(|camera| world.get::<Camera>(camera))
        .and_then(Camera::physical_viewport_rect)
        .map_or(Vec2::ZERO, |viewport| viewport.min.as_vec2());
    let rect = Rect::from_center_size(
        (origin + centre) * scale,
        size * scale,
    );
    let is_in_view = match node.get::<CalculatedClip>() {
        None => true,
        Some(clip) => match clip.rects() {
            None => false,
            Some(clips) => clips.iter().all(|clip| {
                let centre =
                    clip.world_to_clip_local.transform_point2(centre);
                let own = Rect::from_center_size(centre, size);
                let shown = own.intersect(clip.rect).size();
                size == Vec2::ZERO || shown.min_element() > 0.0
            }),
        },
    };
    (rect, is_in_view)
}

/// The node AccessKit knows as `id`.
pub(super) fn entity_of(id: NodeId) -> Option<Entity> {
    Entity::try_from_bits(id.0)
}
