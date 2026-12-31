//! The core's mounted elements, stored as a resource and updated each
//! frame.

use core::marker::PhantomData;
use core::mem::take;
use core::ops::{Deref, DerefMut};

use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::Children;
use bevy::ecs::resource::Resource;
use bevy::ecs::world::World;
use bevy::time::Time;

use crate::backend::Unmounted;
use crate::leave::Entering;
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

/// The roots of the views whose identity changed since the last
/// update. See
/// [`BehaviorExt::identity`](crate::views::BehaviorExt::identity).
#[derive(Resource, Default)]
pub(crate) struct ChangedIdentities(pub(crate) Vec<Entity>);

/// The nodes the theme `T`'s mounts have yet to process: despawned,
/// dirty, or the root of a view whose identity changed. Every theme
/// receives each node, from the queues all of them share.
#[derive(Resource)]
pub(crate) struct Pending<T> {
    despawned: Vec<Entity>,
    dirty: Vec<Entity>,
    changed_identities: Vec<Entity>,
    theme: PhantomData<fn() -> T>,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self {
            despawned: Vec::new(),
            dirty: Vec::new(),
            changed_identities: Vec::new(),
            theme: PhantomData,
        }
    }
}

/// What runs for each theme an app builds views with, without naming
/// the theme.
#[derive(Clone, Copy)]
pub(crate) struct ThemeFns {
    /// Appends the shared queues to its [`Pending`].
    receive: fn(&mut World, &Queued),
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

/// The nodes taken from the shared queues.
struct Queued {
    despawned: Vec<Entity>,
    dirty: Vec<Entity>,
    changed_identities: Vec<Entity>,
}

/// One [`ThemeFns`] per theme an app builds views with.
#[derive(Resource, Default)]
pub(crate) struct Themes(pub(crate) Vec<ThemeFns>);

fn receive<T: Send + Sync + 'static>(
    world: &mut World,
    queued: &Queued,
) {
    let mut pending = world.resource_mut::<Pending<T>>();
    pending.despawned.extend_from_slice(&queued.despawned);
    pending.dirty.extend_from_slice(&queued.dirty);
    pending
        .changed_identities
        .extend_from_slice(&queued.changed_identities);
}

/// Moves the shared queues into every theme's [`Pending`].
fn fan_out(world: &mut World) {
    let queued = Queued {
        despawned: take(&mut world.resource_mut::<Unmounted>().0),
        dirty: take(&mut world.resource_mut::<DirtyNodes>().0),
        changed_identities: take(
            &mut world.resource_mut::<ChangedIdentities>().0,
        ),
    };
    if queued.despawned.is_empty()
        && queued.dirty.is_empty()
        && queued.changed_identities.is_empty()
    {
        return;
    }
    let themes = world.resource::<Themes>().0.clone();
    for theme in themes {
        (theme.receive)(world, &queued);
    }
}

/// Skips the transitions of every node of the views whose identity
/// changed.
fn skip_transitions<T: Send + Sync + 'static>(
    world: &mut World,
    mounts: &mut Mounts<T>,
) {
    let mut nodes = take(
        &mut world.resource_mut::<Pending<T>>().changed_identities,
    );
    let mut entering = Vec::new();
    while let Some(node) = nodes.pop() {
        mounts.skip_transitions(node);
        // This update writes it in its entering state, and the next
        // one without.
        if world.get::<Entering>(node).is_some() {
            entering.push(node);
        }
        if let Some(children) = world.get::<Children>(node) {
            nodes.extend(children.iter());
        }
    }
    world.resource_mut::<Pending<T>>().changed_identities = entering;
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
    let despawned =
        take(&mut world.resource_mut::<Pending<T>>().despawned);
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
        let dirty =
            take(&mut world.resource_mut::<Pending<T>>().dirty);
        for node in dirty {
            mounts.mark_dirty(node);
        }
        world.resource_scope::<Theme<T>, _>(|world, theme| {
            mounts.0.update_structure(world, &theme.0);
            // A rebuild despawns nodes whose elements are still
            // mounted.
            drain_unmounted(world, &mut mounts);
            skip_transitions(world, &mut mounts);
            mounts.0.update_elements(world, &theme.0, tick);
        });
    });
}
