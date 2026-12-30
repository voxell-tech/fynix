//! What assistive technology reads and requests, while there is any.

use core::time::Duration;

use accesskit::{Action, Role};
use bevy::a11y::{
    AccessibilityNode, AccessibilityRequested, ActionRequest,
};
use bevy::ecs::component::Component;
use bevy::ecs::entity::{Entity, EntityHashSet};
use bevy::ecs::error::warn;
use bevy::ecs::message::MessageReader;
use bevy::ecs::query::With;
use bevy::ecs::system::{Commands, Local, Res};
use bevy::ecs::world::World;
use bevy::time::{Real, Time};

use super::tree::{
    entity_of, given_name, given_value, is_given_action,
};
use super::{Accessible, perform, read};

/// How often names and texts are published again.
const PERIOD: Duration = Duration::from_millis(200);

/// On a node: what was published for it, from what it contains and
/// what it answers. Its own description has none of it.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Published {
    pub(super) name: Option<String>,
    pub(super) value: Option<String>,
    pub(super) actions: Vec<Action>,
}

/// Whether there is assistive technology to publish for.
pub(super) fn is_requested(
    requested: Res<AccessibilityRequested>,
) -> bool {
    requested.get()
}

/// Runs what assistive technology requested of the controls.
pub(super) fn answer_requests(
    mut requests: MessageReader<ActionRequest>,
    mut commands: Commands,
) {
    for ActionRequest(request) in requests.read() {
        let Some(node) = entity_of(request.target_node) else {
            continue;
        };
        let (action, data) = (request.action, request.data.clone());
        commands.queue_handled(
            move |world: &mut World| {
                perform(world, node, action, data)
            },
            warn,
        );
    }
}

/// Publishes the name and the value of each control that has them
/// from its content, the actions it answers without a handler, and
/// each text, which assistive technology reads nowhere else.
pub(super) fn publish(
    world: &mut World,
    mut last: Local<Option<Duration>>,
) {
    let now = world
        .get_resource::<Time<Real>>()
        .map_or(Duration::ZERO, Time::elapsed);
    if last.is_some_and(|last| now < last + PERIOD) {
        return;
    }
    *last = Some(now);
    let mut shown = EntityHashSet::default();
    for part in read(world) {
        publish_part(world, &part, &mut shown);
    }
    // A text that became empty is in the tree no more.
    let gone = world
        .query_filtered::<Entity, With<Published>>()
        .iter(world)
        .filter(|node| !shown.contains(node))
        .collect::<Vec<_>>();
    for node in gone {
        set_published(world, node, Role::Label, Published::default());
    }
}

fn publish_part(
    world: &mut World,
    part: &Accessible,
    shown: &mut EntityHashSet,
) {
    shown.insert(part.node);
    for child in &part.children {
        publish_part(world, child, shown);
    }
    let Ok(entity) = world.get_entity(part.node) else {
        return;
    };
    let described = entity
        .get::<AccessibilityNode>()
        .map(|described| &described.0);
    let is_text = part.is_text();
    let name = Some(part.name.as_str())
        .filter(|name| !is_text && !name.is_empty())
        .filter(|_| {
            described.is_none_or(|described| {
                given_name(&entity, described).is_none()
            })
        })
        .map(str::to_string);
    let value = if is_text {
        Some(part.name.clone())
    } else {
        part.value.clone().filter(|_| {
            described.is_none_or(|node| {
                node.numeric_value().is_none()
                    && given_value(&entity, node).is_none()
            })
        })
    };
    let actions = part
        .actions
        .iter()
        .copied()
        .chain([Action::ScrollIntoView])
        .filter(|&action| !is_given_action(&entity, action))
        .collect();
    let published = Published {
        name,
        value,
        actions,
    };
    set_published(world, part.node, part.role, published);
}

/// Publishes `new` for `node`, whose role is `role` if it has no
/// description yet, in place of what was published for it before.
/// What it was given itself since then stays.
fn set_published(
    world: &mut World,
    node: Entity,
    role: Role,
    new: Published,
) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    let old = entity.get::<Published>().cloned().unwrap_or_default();
    if old == new {
        return;
    }
    let mut described = entity
        .get::<AccessibilityNode>()
        .map(|described| described.0.clone())
        .unwrap_or_else(|| accesskit::Node::new(role));
    match &new.name {
        Some(name) => described.set_label(name.as_str()),
        None if described.label() == old.name.as_deref() => {
            described.clear_label();
        }
        None => {}
    }
    match &new.value {
        Some(value) => described.set_value(value.as_str()),
        None if described.value() == old.value.as_deref() => {
            described.clear_value();
        }
        None => {}
    }
    for &action in &old.actions {
        described.remove_action(action);
    }
    for &action in &new.actions {
        described.add_action(action);
    }
    entity.insert(AccessibilityNode(described));
    if new == Published::default() {
        entity.remove::<Published>();
    } else {
        entity.insert(new);
    }
}
