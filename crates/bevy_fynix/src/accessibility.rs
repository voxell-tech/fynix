//! The interface to whoever uses it without looking at it: assistive
//! technology, tests and AI agents.
//!
//! Every control publishes its role, name, value, states and actions
//! on its node's [`AccessibilityNode`], in AccessKit's vocabulary.
//! The same description serves all three:
//!
//! - [`read`] returns the tree of the controls and texts shown, and
//!   [`outline()`] writes it as text, one line each.
//! - [`find`] returns the control a [`Locator`] names, such as
//!   `Details > Position > x`.
//! - [`perform()`] runs an [`Action`] of a control: a press, a new
//!   value. The pointer is not involved, and neither is the focus
//!   unless the control moves it, as a menu does that opens. So
//!   several can use one interface at the same time.
//! - A request from a screen reader runs the same way.
//!
//! A control of an app's own describes itself with [`describe`] and
//! answers actions with [`on_action`], or as a view with
//! [`AccessibleExt`].

use std::sync::Arc;

mod locate;
mod outline;
mod perform;
mod publish;
mod tree;

pub use accesskit::{self, Action, ActionData, Role, Toggled};
use bevy::a11y::AccessibilityNode;
use bevy::app::{App, PostUpdate};
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::world::World;
use bevy::ui_widgets::Button;
pub use locate::{
    Locator, NotFound, Step, find, find_for, find_group_in, find_in,
};
pub use outline::{changes, outline};
pub use perform::{Refused, allowed, perform};
use publish::Published;
use tree::given_role;
pub use tree::{Accessible, read, read_under};

use crate::prop::Prop;
use crate::{Bevy, Cx, View};

pub(crate) fn plugin(app: &mut App) {
    app.add_message::<bevy::a11y::ActionRequest>()
        .init_resource::<bevy::a11y::AccessibilityRequested>()
        .add_systems(
            PostUpdate,
            (
                publish::answer_requests,
                publish::publish.run_if(publish::is_requested),
            )
                .chain()
                .before(bevy::a11y::AccessibilitySystems::Update),
        );
}

/// On a node hidden until the pointer is near it, such as the cross
/// that closes a tab. It is part of the tree while it is hidden.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ShownOnHover;

/// What runs with the world, the node and the data of a request when
/// an action is requested. An error is a sentence for whoever
/// requested it.
pub type ActionHandler = Box<
    dyn Fn(
            &mut World,
            Entity,
            Option<&ActionData>,
        ) -> Result<(), String>
        + Send
        + Sync,
>;

/// The handlers of a node.
#[derive(Component, Default)]
struct ActionHandlers(Vec<Answer>);

/// What answers `action` of a node.
struct Answer {
    action: Action,
    handler: Arc<ActionHandler>,
    is_running: bool,
}

/// Edits the description of `node`, which gets one if it has none.
pub fn describe(
    world: &mut World,
    node: Entity,
    edit: impl FnOnce(&mut accesskit::Node),
) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    if let Some(mut described) = entity.get_mut::<AccessibilityNode>()
    {
        edit(&mut described.0);
        return;
    }
    let mut described = accesskit::Node::new(Role::GenericContainer);
    edit(&mut described);
    entity.insert(AccessibilityNode(described));
}

/// Calls `node` what the texts at `label` say. One that is nothing
/// else becomes the group of what is in it.
pub fn label_with(world: &mut World, node: Entity, label: Entity) {
    describe(world, node, |described| {
        if described.role() == Role::GenericContainer {
            described.set_role(Role::Group);
        }
    });
    if let Ok(mut entity) = world.get_entity_mut(node) {
        entity
            .entry::<LabelledBy>()
            .or_default()
            .get_mut()
            .0
            .push(label);
    }
}

/// On a node: the nodes whose texts are its name. AccessKit receives
/// the name only. It panics on a `labelled_by` whose node is not in
/// its tree, such as a label that was despawned.
#[derive(Component, Debug, Default)]
struct LabelledBy(Vec<Entity>);

/// Runs `handler` when `action` is requested of `node`, instead of
/// the handler it had for it.
///
/// The handler may [`perform`](perform()) any action, of `node` as
/// well. `action` itself then does what it does without a handler,
/// such as the press of a button.
pub fn on_action(
    world: &mut World,
    node: Entity,
    action: Action,
    handler: ActionHandler,
) {
    describe(world, node, |described| described.add_action(action));
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    let mut handlers = entity.entry::<ActionHandlers>().or_default();
    let mut handlers = handlers.get_mut();
    handlers.0.retain(|answer| answer.action != action);
    handlers.0.push(Answer {
        action,
        handler: Arc::new(handler),
        is_running: false,
    });
    if let Some(mut published) = entity.get_mut::<Published>() {
        published.actions.retain(|&other| other != action);
    }
}

/// Says that `node` is activated by a press, as a button is unless it
/// was given another role.
pub(crate) fn describe_activation(world: &mut World, node: Entity) {
    let is_button = world.get_entity(node).is_ok_and(|entity| {
        entity.contains::<Button>()
            && entity.get::<AccessibilityNode>().is_none_or(
                |described| given_role(&entity, described).is_none(),
            )
    });
    describe(world, node, |described| {
        if is_button {
            described.set_role(Role::Button);
        }
        described.add_action(Action::Click);
    });
}

/// The text of `data`, for a handler of [`Action::SetValue`].
pub fn requested_text(
    data: Option<&ActionData>,
) -> Result<String, String> {
    match data {
        Some(ActionData::Value(text)) => Ok(text.to_string()),
        Some(ActionData::NumericValue(number)) => {
            Ok(number.to_string())
        }
        _ => Err("it needs a text to be set to".into()),
    }
}

/// The number of `data`, for a handler of [`Action::SetValue`].
pub fn requested_number(
    data: Option<&ActionData>,
) -> Result<f64, String> {
    match data {
        Some(ActionData::NumericValue(number))
            if number.is_finite() =>
        {
            Ok(*number)
        }
        Some(ActionData::Value(text)) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
            .ok_or_else(|| format!("{text:?} is not a number")),
        _ => Err("it needs a number to be set to".into()),
    }
}

/// The state `data` requests, on or off, for a handler of
/// [`Action::SetValue`].
pub fn requested_state(
    data: Option<&ActionData>,
) -> Result<bool, String> {
    let text = requested_text(data)?;
    match text.trim().to_lowercase().as_str() {
        "true" | "on" | "1" => Ok(true),
        "false" | "off" | "0" => Ok(false),
        _ => Err(format!("{text:?} is neither true nor false")),
    }
}

/// The index in `options` of the one `data` requests, for a handler
/// of [`Action::SetValue`]. It matches as it is written, or else in
/// any case.
pub fn requested_option(
    data: Option<&ActionData>,
    options: &[String],
) -> Result<usize, String> {
    let text = requested_text(data)?;
    let wanted = text.trim().to_lowercase();
    options
        .iter()
        .position(|option| *option == text)
        .or_else(|| {
            options.iter().position(|option| {
                option.trim().to_lowercase() == wanted
            })
        })
        .ok_or_else(|| {
            format!(
                "{text:?} is not one of its options, which are \
                 {options:?}"
            )
        })
}

/// A view whose root node has a name.
pub struct Named<V> {
    view: V,
    name: Prop<String>,
}

/// A view whose root node answers an action.
pub struct Answering<V> {
    view: V,
    action: Action,
    handler: ActionHandler,
}

/// A view whose root node's description follows a value.
pub struct Following<V, P, F> {
    view: V,
    value: Prop<P>,
    edit: F,
}

/// A view whose root node's description is edited.
pub struct Edited<V, F> {
    view: V,
    edit: F,
}

impl<T: 'static, V: View<Bevy, T>> View<Bevy, T> for Named<V> {
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.view.build(cx);
        cx.effect(node, self.name, |world, node, name: &String| {
            describe(world, node, |described| {
                if name.is_empty() {
                    described.clear_label();
                } else {
                    described.set_label(name.as_str());
                }
            });
        });
        node
    }
}

impl<T, V: View<Bevy, T>> View<Bevy, T> for Answering<V> {
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.view.build(cx);
        on_action(cx.world, node, self.action, self.handler);
        node
    }
}

impl<T, V, F> View<Bevy, T> for Edited<V, F>
where
    V: View<Bevy, T>,
    F: FnOnce(&mut accesskit::Node),
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.view.build(cx);
        describe(cx.world, node, self.edit);
        node
    }
}

impl<T, V, P, F> View<Bevy, T> for Following<V, P, F>
where
    T: 'static,
    V: View<Bevy, T>,
    P: Clone + PartialEq + Send + Sync + 'static,
    F: Fn(&mut accesskit::Node, &P) + Send + Sync + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.view.build(cx);
        let edit = self.edit;
        cx.effect(node, self.value, move |world, node, value: &P| {
            describe(world, node, |described| {
                edit(described, value);
            });
        });
        node
    }
}

/// What any view can say of itself, and answer.
pub trait AccessibleExt: Sized {
    /// This view, called `name`: for a control whose content does not
    /// say what it is, such as an icon. A name on a frame around one
    /// control names the control.
    fn named(self, name: impl Into<Prop<String>>) -> Named<Self> {
        Named {
            view: self,
            name: name.into(),
        }
    }

    /// This view, its root node running `handler` when `action` is
    /// requested of it.
    fn answering(
        self,
        action: Action,
        handler: impl Fn(
            &mut World,
            Entity,
            Option<&ActionData>,
        ) -> Result<(), String>
        + Send
        + Sync
        + 'static,
    ) -> Answering<Self> {
        Answering {
            view: self,
            action,
            handler: Box::new(handler),
        }
    }

    /// This view, the description of its root node edited with
    /// `edit`.
    fn describing<F: FnOnce(&mut accesskit::Node)>(
        self,
        edit: F,
    ) -> Edited<Self, F> {
        Edited { view: self, edit }
    }

    /// This view, the description of its root node edited with
    /// `edit` and each value `value` has: whether what is shown is
    /// selected, or open.
    fn describing_as<P, F>(
        self,
        value: impl Into<Prop<P>>,
        edit: F,
    ) -> Following<Self, P, F>
    where
        F: Fn(&mut accesskit::Node, &P) + Send + Sync + 'static,
    {
        Following {
            view: self,
            value: value.into(),
            edit,
        }
    }
}

impl<V> AccessibleExt for V {}
