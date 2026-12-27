//! What assistive technology reads and requests, while there is any.

use core::time::Duration;

use bevy::a11y::{
    AccessibilityNode, AccessibilityRequested, ActionRequest,
};
use bevy::ecs::component::Component;
use bevy::ecs::error::warn;
use bevy::ecs::message::MessageReader;
use bevy::ecs::system::{Commands, Local};
use bevy::ecs::world::World;
use bevy::time::{Real, Time};

use super::tree::{entity_of, given_name};
use super::{Accessible, perform, read};

/// How often names and texts are published again.
const PERIOD: Duration = Duration::from_millis(200);

/// On a node: the name and the value published for it, from what it
/// contains. It was given neither itself.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Published {
    pub(super) name: Option<String>,
    pub(super) value: Option<String>,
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
/// from its content, and each text, which assistive technology reads
/// nowhere else. Nothing runs while there is no assistive technology.
pub(super) fn publish(
    world: &mut World,
    mut last: Local<Option<Duration>>,
) {
    if !world.resource::<AccessibilityRequested>().get() {
        return;
    }
    let now = world
        .get_resource::<Time<Real>>()
        .map_or(Duration::ZERO, Time::elapsed);
    if last.is_some_and(|last| now < last + PERIOD) {
        return;
    }
    *last = Some(now);
    for part in read(world) {
        publish_part(world, &part);
    }
}

fn publish_part(world: &mut World, part: &Accessible) {
    for child in &part.children {
        publish_part(world, child);
    }
    let Ok(mut entity) = world.get_entity_mut(part.node) else {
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
                given_name(&entity.as_readonly(), described).is_none()
            })
        })
        .map(str::to_string);
    let value = if is_text {
        Some(part.name.clone())
    } else {
        part.value.clone().filter(|_| {
            described
                .is_none_or(|node| node.numeric_value().is_none())
        })
    };
    let published = Published { name, value };
    if entity.get::<Published>() == Some(&published) {
        return;
    }
    let mut node = described
        .cloned()
        .unwrap_or_else(|| accesskit::Node::new(part.role));
    if let Some(name) = &published.name {
        node.set_label(name.as_str());
    }
    if let Some(value) = &published.value {
        node.set_value(value.as_str());
    }
    entity.insert((AccessibilityNode(node), published));
}
