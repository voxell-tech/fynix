//! The core's mounted elements, stored as a resource and updated each
//! frame.

use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};

use bevy::ecs::entity::Entity;
use bevy::ecs::resource::Resource;
use bevy::ecs::world::World;
use bevy::time::Time;

use crate::backend::Unmounted;
use crate::state::DirtyNodes;
use crate::transition::ReducedMotion;
use crate::{Bevy, Theme};

/// Every mounted element built with the theme `T`.
#[derive(Resource)]
pub struct Mounts<T: 'static>(pub fynix::Mounted<Bevy, T>);

impl<T: 'static> Default for Mounts<T> {
    fn default() -> Self {
        Self(fynix::Mounted::default())
    }
}

impl<T: 'static> Deref for Mounts<T> {
    type Target = fynix::Mounted<Bevy, T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: 'static> DerefMut for Mounts<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// The despawned and dirty nodes the theme `T`'s mounts have yet to
/// process. Every theme receives each node, from the queues all of
/// them share.
#[derive(Resource)]
pub(crate) struct Pending<T> {
    despawned: Vec<Entity>,
    dirty: Vec<Entity>,
    theme: PhantomData<fn() -> T>,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self {
            despawned: Vec::new(),
            dirty: Vec::new(),
            theme: PhantomData,
        }
    }
}

/// What runs for each theme an app builds views with, without naming
/// the theme.
#[derive(Clone, Copy)]
pub(crate) struct ThemeFns {
    /// Appends the despawned and dirty nodes to its [`Pending`].
    receive: fn(&mut World, &[Entity], &[Entity]),
    /// See [`refresh`].
    refresh: fn(&mut World, Entity),
}

impl ThemeFns {
    pub(crate) fn of<T: Send + Sync + 'static>() -> Self {
        Self {
            receive: receive::<T>,
            refresh: refresh_for::<T>,
        }
    }
}

/// One [`ThemeFns`] per theme an app builds views with.
#[derive(Resource, Default)]
pub(crate) struct Themes(pub(crate) Vec<ThemeFns>);

fn receive<T: Send + Sync + 'static>(
    world: &mut World,
    despawned: &[Entity],
    dirty: &[Entity],
) {
    let mut pending = world.resource_mut::<Pending<T>>();
    pending.despawned.extend_from_slice(despawned);
    pending.dirty.extend_from_slice(dirty);
}

/// Moves the shared queues into every theme's [`Pending`].
fn fan_out(world: &mut World) {
    let despawned =
        core::mem::take(&mut world.resource_mut::<Unmounted>().0);
    let dirty =
        core::mem::take(&mut world.resource_mut::<DirtyNodes>().0);
    if despawned.is_empty() && dirty.is_empty() {
        return;
    }
    let themes = world.resource::<Themes>().0.clone();
    for theme in themes {
        (theme.receive)(world, &despawned, &dirty);
    }
}

/// Has `node` follow what its bound values are now, ahead of the next
/// update. Nothing happens while an update runs.
pub(crate) fn refresh(world: &mut World, node: Entity) {
    // A despawned node keeps its effects until the next update.
    if world.get_entity(node).is_err() {
        return;
    }
    let themes = world
        .get_resource::<Themes>()
        .map(|themes| themes.0.clone())
        .unwrap_or_default();
    for theme in themes {
        (theme.refresh)(world, node);
    }
}

fn refresh_for<T: Send + Sync + 'static>(
    world: &mut World,
    node: Entity,
) {
    if !world.contains_resource::<Mounts<T>>()
        || !world.contains_resource::<Theme<T>>()
    {
        return;
    }
    world.resource_scope::<Mounts<T>, _>(|world, mut mounts| {
        world.resource_scope::<Theme<T>, _>(|world, theme| {
            mounts.0.refresh(world, &theme.0, node);
        });
    });
}

/// Unmounts the nodes despawned since the last drain.
fn drain_unmounted<T: Send + Sync + 'static>(
    world: &mut World,
    mounts: &mut Mounts<T>,
) {
    fan_out(world);
    let despawned = core::mem::take(
        &mut world.resource_mut::<Pending<T>>().despawned,
    );
    for node in despawned {
        mounts.unmount(node);
    }
}

/// Rebuilds what the world's changes require, then updates every
/// mounted element.
pub(crate) fn update<T: Send + Sync + 'static>(world: &mut World) {
    let tick = fynix::Tick {
        delta: world.resource::<Time>().delta(),
        reduced_motion: world
            .get_resource::<ReducedMotion>()
            .is_some_and(|reduced| reduced.0),
    };
    world.resource_scope::<Mounts<T>, _>(|world, mut mounts| {
        drain_unmounted(world, &mut mounts);
        // The states an effect sets are dirty for this update too.
        mounts.0.run_effects(world);
        fan_out(world);
        let dirty = core::mem::take(
            &mut world.resource_mut::<Pending<T>>().dirty,
        );
        for node in dirty {
            mounts.mark_dirty(node);
        }
        world.resource_scope::<Theme<T>, _>(|world, theme| {
            mounts.0.update_structure(world, &theme.0);
            // A rebuild despawns nodes whose elements are still
            // mounted.
            drain_unmounted(world, &mut mounts);
            mounts.0.update_elements(world, &theme.0, tick);
        });
    });
}
