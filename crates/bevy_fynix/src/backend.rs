//! The Bevy backend of the core.

use core::any::TypeId;

use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::lifecycle::Despawn;
use bevy::ecs::observer::On;
use bevy::ecs::resource::Resource;
use bevy::ecs::system::ResMut;
use bevy::ecs::world::{EntityWorldMut, World};
use bevy::ui::Node;

/// Bevy's ECS, with `bevy_ui` doing layout, text and picking.
pub struct Bevy;

/// The UI nodes despawned since the last update.
#[derive(Resource, Default, Debug)]
pub struct Unmounted(pub Vec<Entity>);

/// A child its parent spawned for itself, retained when the views
/// under the parent are reordered.
#[derive(Component, Default)]
pub(crate) struct Retained;

/// A change to a node as it is spawned.
type SpawnHook = Box<dyn FnOnce(&mut EntityWorldMut) + Send + Sync>;

/// What is applied to the next node spawned before anything is
/// written to it, pushed by [`SpawnedWith`](crate::views::SpawnedWith).
#[derive(Resource, Default)]
pub(crate) struct SpawnHooks(Vec<SpawnHook>);

impl SpawnHooks {
    /// Queues `hook` to run on the next node spawned.
    pub(crate) fn push(
        &mut self,
        hook: impl FnOnce(&mut EntityWorldMut) + Send + Sync + 'static,
    ) {
        self.0.push(Box::new(hook));
    }

    /// Clears what would have been applied to the next node.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Queues every despawned [`Node`]. Only a queue, as the mounts are
/// removed from the world while they update, and a despawn can happen
/// then.
pub(crate) fn queue_unmounted(
    despawn: On<Despawn<Node>>,
    mut queue: ResMut<Unmounted>,
) {
    queue.0.push(despawn.entity);
}

impl fynix::Backend for Bevy {
    type World = World;
    type Node = Entity;

    fn spawn(
        world: &mut World,
        parent: Option<Entity>,
        _kind: Option<TypeId>,
    ) -> Entity {
        let hooks = world
            .get_resource_mut::<SpawnHooks>()
            .map(|mut queued| core::mem::take(&mut queued.0))
            .unwrap_or_default();
        let mut entity = match parent {
            Some(parent) => {
                world.spawn((Node::default(), ChildOf(parent)))
            }
            None => world.spawn(Node::default()),
        };
        for hook in hooks {
            hook(&mut entity);
        }
        entity.id()
    }

    fn despawn(world: &mut World, node: Entity) {
        if let Ok(node) = world.get_entity_mut(node) {
            node.despawn();
        }
    }

    fn is_spawned(world: &World, node: Entity) -> bool {
        world.get_entity(node).is_ok()
    }

    fn reorder(
        world: &mut World,
        parent: Entity,
        children: &[Entity],
    ) {
        // Ahead of the views, where it was spawned: what the node
        // spawned for itself.
        let retained = world
            .get::<Children>(parent)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&child| world.get::<Retained>(child).is_some());
        let all = retained
            .chain(children.iter().copied())
            .collect::<Vec<_>>();
        world.entity_mut(parent).replace_children(&all);
    }

    fn leave(world: &mut World, node: Entity) {
        crate::leave::leave(world, node);
    }

    fn hold(world: &mut World, node: Entity) {
        crate::leave::hold(world, node);
    }

    fn collapse(world: &mut World, node: Entity, progress: f32) {
        crate::leave::collapse(world, node, progress);
    }

    fn release(world: &mut World, node: Entity) {
        crate::leave::release(world, node);
    }
}
