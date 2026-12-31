//! Modifiers adding behaviour, a record, or a scoped tone to any
//! [`Bevy`] view. Each acts on the root node of the view it wraps.

use bevy::ecs::bundle::Bundle;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::observer::On;
use bevy::ecs::query::With;
use bevy::ecs::system::{Commands, Query};
use bevy::ecs::world::World;
use bevy::ui_widgets::Activate;

use crate::backend::SpawnHooks;
use crate::interactive::activate_with;
use crate::mounted::ChangedIdentities;
use crate::prop::Signal;
use crate::tokens::Tone;
use crate::views::{Icon, Label, Rich};
use crate::{Bevy, Cx, View};

/// A handler run with the whole world and the node it was triggered
/// on.
pub(crate) type Handler =
    Box<dyn Fn(&mut World, Entity) + Send + Sync>;

/// The handlers a node runs on [`Activate`], in the order given.
#[derive(Component)]
pub(crate) struct ActivateHandlers(Vec<Handler>);

/// A view whose root node runs a handler with itself when activated.
pub struct OnActivateWith<V> {
    inner: V,
    handler: Handler,
}

/// A view whose root node has a component.
pub struct Tagged<V, C> {
    inner: V,
    component: C,
}

/// A view whose root node has a bundle from the moment it is
/// spawned, before anything is written to it.
pub struct SpawnedWith<V, N> {
    inner: V,
    bundle: N,
}

/// A view that skips its transitions when its identity changes. See
/// [`BehaviorExt::identity`].
pub struct Identified<V, I> {
    inner: V,
    identity: Signal<I>,
}

/// A view built under set rules setting a default tone on every
/// [`Label`], [`Rich`] and [`Icon`] in it.
pub struct Toned<V> {
    inner: V,
    tone: Tone,
}

pub(crate) fn activated(
    activate: On<Activate>,
    handled: Query<(), With<ActivateHandlers>>,
    mut commands: Commands,
) {
    let node = activate.event_target();
    if !handled.contains(node) {
        return;
    }
    commands.queue(move |world: &mut World| {
        let Some(handlers) =
            world.get_entity_mut(node).ok().and_then(|mut entity| {
                let mut kept =
                    entity.get_mut::<ActivateHandlers>()?;
                Some(core::mem::take(&mut kept.0))
            })
        else {
            return;
        };
        for handler in &handlers {
            handler(world, node);
        }
        if let Ok(mut entity) = world.get_entity_mut(node)
            && let Some(mut kept) =
                entity.get_mut::<ActivateHandlers>()
        {
            let added = core::mem::replace(&mut kept.0, handlers);
            kept.0.extend(added);
        }
    });
}

/// Runs `handler` too whenever `node` is activated, after the
/// handlers it was given before.
pub(crate) fn add_activate(
    world: &mut World,
    node: Entity,
    handler: Handler,
) {
    let Ok(mut entity) = world.get_entity_mut(node) else {
        return;
    };
    match entity.get_mut::<ActivateHandlers>() {
        Some(mut existing) => existing.0.push(handler),
        None => {
            entity.insert(ActivateHandlers(vec![handler]));
        }
    }
}

impl<T, V: View<Bevy, T>> View<Bevy, T> for OnActivateWith<V> {
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.inner.build(cx);
        activate_with(cx.world, node, self.handler);
        node
    }
}

impl<T, V: View<Bevy, T>, C: Component> View<Bevy, T>
    for Tagged<V, C>
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.inner.build(cx);
        cx.world.entity_mut(node).insert(self.component);
        node
    }
}

impl<T, V, N> View<Bevy, T> for SpawnedWith<V, N>
where
    V: View<Bevy, T>,
    N: Bundle,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let bundle = self.bundle;
        cx.world.init_resource::<SpawnHooks>();
        cx.world.resource_mut::<SpawnHooks>().push(move |entity| {
            entity.insert(bundle);
        });
        let node = self.inner.build(cx);
        // If the view spawned nothing, no other node receives it.
        cx.world.resource_mut::<SpawnHooks>().clear();
        node
    }
}

impl<T: 'static, V, I> View<Bevy, T> for Identified<V, I>
where
    V: View<Bevy, T>,
    I: PartialEq + Clone + Send + Sync + 'static,
{
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let node = self.inner.build(cx);
        let mut is_built = false;
        cx.effect(
            node,
            self.identity.into(),
            move |world, node, _: &I| {
                // The first run is for the identity it is built with.
                if core::mem::replace(&mut is_built, true) {
                    world
                        .resource_mut::<ChangedIdentities>()
                        .0
                        .push(node);
                }
            },
        );
        node
    }
}

impl<T: 'static, V: View<Bevy, T>> View<Bevy, T> for Toned<V> {
    fn build(self, cx: &mut Cx<'_, Bevy, T>) -> Entity {
        let tone = self.tone;
        cx.scope(|cx| {
            cx.set::<Label>(move |label, _| label.tone(tone));
            cx.set::<Icon>(move |icon, _| icon.tone(tone));
            cx.set::<Rich>(move |rich, _| rich.tone(tone));
            self.inner.build(cx)
        })
    }
}

/// The behaviour modifiers available on any view.
pub trait BehaviorExt: Sized {
    /// This view, running `handler` when its root node is activated,
    /// as [`on_activate`](crate::interact::InteractExt::on_activate)
    /// does, with the root node passed to `handler` too.
    fn on_activate_with(
        self,
        handler: impl Fn(&mut World, Entity) + Send + Sync + 'static,
    ) -> OnActivateWith<Self> {
        OnActivateWith {
            inner: self,
            handler: Box::new(handler),
        }
    }

    /// This view, with `component` on its root node.
    fn tagged<C: Component>(self, component: C) -> Tagged<Self, C> {
        Tagged {
            inner: self,
            component,
        }
    }

    /// This view, with `bundle` on its root node from the start, so
    /// a state rule on a component in it applies from the first write
    /// rather than the next update. It is inserted on the first node
    /// the view spawns, which is its root. Use
    /// [`tagged`](Self::tagged) for a component that need not be
    /// there for the first write.
    fn spawned_with<N: Bundle>(
        self,
        bundle: N,
    ) -> SpawnedWith<Self, N> {
        SpawnedWith {
            inner: self,
            bundle,
        }
    }

    /// This view, identified by the value of `identity`, such as the
    /// item a row of a list shows. When it changes, the view shows
    /// something else, which is not a change to animate: what changes
    /// in the view in the same update is written without its
    /// transition, what the view builds or drops then appears and
    /// disappears at once, and a transition in progress finishes.
    ///
    /// The view is kept and follows its signals, where a
    /// [`keyed`](crate::keyed) view is dropped and built again when
    /// its key changes. That suits a view that shows one item after
    /// another, such as a row of a
    /// [`virtual_list`](crate::views::virtual_list()).
    ///
    /// ```ignore
    /// row_view(slot).identity(resource(move |files: &Files| {
    ///     files.shown.get(slot).map(|file| file.path.clone())
    /// }))
    /// ```
    fn identity<I>(self, identity: Signal<I>) -> Identified<Self, I> {
        Identified {
            inner: self,
            identity,
        }
    }

    /// This view, with `tone` the default for every label, rich text
    /// and icon in it. It is not called `tone`, which each of them
    /// uses for its own prop.
    fn toned(self, tone: Tone) -> Toned<Self> {
        Toned { inner: self, tone }
    }
}

impl<V> BehaviorExt for V {}
