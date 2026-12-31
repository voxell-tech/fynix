//! Elements whose props can change after they are built, kept in sync
//! with the world.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use alloc::vec::Vec;
use core::any::TypeId;
use core::marker::PhantomData;
use core::time::Duration;

use hashbrown::{HashMap, HashSet};
use typarena::type_table::TypeTable;

use crate::backend::Backend;
use crate::layer::Live;
use crate::rules::RuleArena;
use crate::transition::Curve;
use crate::view::Element;

/// A set of structural views built together, dropped together.
pub(crate) type Group = u32;

/// A view that builds and drops parts of the tree as the world
/// changes.
pub(crate) trait Structure<B: Backend, T>:
    Send + Sync
{
    /// Rebuilds what the world's changes require.
    fn update(
        &mut self,
        id: Group,
        world: &mut B::World,
        theme: &T,
        mounted: &mut Mounted<B, T>,
    );

    /// Releases the rules it captured.
    fn release(&mut self, rules: &mut RuleArena);

    /// The groups it built views in besides its own: an `each` has
    /// one per row. They are dropped with it.
    fn groups(&self, _groups: &mut Vec<Group>) {}
}

/// One registered structural view.
struct Slot<B: Backend, T> {
    /// The group the slot was built in.
    parent: Option<Group>,
    container: B::Node,
    structure: Box<dyn Structure<B, T>>,
}

/// What one update runs with.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tick {
    /// Time since the last update, what transitions advance by.
    pub delta: Duration,
    /// Whether every transition finishes at once, and every step of
    /// a view animating in or out, its fade and the growing or
    /// shrinking of its space, is skipped.
    pub reduced_motion: bool,
}

/// Updates every mounted element of one kind, skipping the
/// transitions on the nodes given, and returns whether any prop of
/// one is still transitioning.
type UpdateFn<B, T> = fn(
    &mut TypeTable<<B as Backend>::Node>,
    &mut <B as Backend>::World,
    &T,
    Tick,
    &HashSet<<B as Backend>::Node>,
) -> bool;

/// How many elements of one kind are mounted.
type CountFn<B> = fn(&TypeTable<<B as Backend>::Node>) -> usize;

/// Acts on the mounted element of one kind on a node, without naming
/// the kind.
type NodeFn<B> =
    fn(&mut TypeTable<<B as Backend>::Node>, <B as Backend>::Node);

/// Updates the mounted element of one kind on a node.
type RefreshFn<B, T> = fn(
    &mut TypeTable<<B as Backend>::Node>,
    <B as Backend>::Node,
    &mut <B as Backend>::World,
    &T,
);

/// What [`Mounted`] does to a node's element, for the element's kind.
struct Hooks<B: Backend, T> {
    mark: NodeFn<B>,
    remove: NodeFn<B>,
    refresh: RefreshFn<B, T>,
}

/// A dropped view's root, kept while it animates out: first its
/// elements transition to their leaving state, then the space it
/// occupies collapses, then it is despawned.
struct Leaving {
    curve: Curve,
    elapsed: Duration,
    collapsing: bool,
    /// How much of the space was already gone when the collapse
    /// began: 0 unless the view left before it was whole.
    from: f32,
}

/// A built view's root, kept while it animates in: it waits for the
/// views that left in its place, then its space expands, then it is
/// released and its elements transition from their entering state.
struct Entering<N> {
    curve: Curve,
    elapsed: Duration,
    /// The roots whose leaving it waits for.
    after: Vec<N>,
    /// Whether a layout has had the chance to run since it was held.
    laid_out: bool,
    expanding: bool,
}

/// How far `elapsed` is through `duration`, which it is under.
fn fraction(elapsed: Duration, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    elapsed.as_secs_f32() / duration.as_secs_f32()
}

impl<B: Backend, T> Clone for Hooks<B, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: Backend, T> Copy for Hooks<B, T> {}

/// An effect's check and run, called with its node at every update.
pub(crate) type EffectFn<B> = Box<
    dyn FnMut(&mut <B as Backend>::World, <B as Backend>::Node)
        + Send
        + Sync,
>;

/// Every mounted element built with the theme `T`: one column per
/// kind of element, keyed by its node, and one update per kind to
/// walk it.
pub struct Mounted<B: Backend, T> {
    table: TypeTable<B::Node>,
    updates: Vec<UpdateFn<B, T>>,
    counts: Vec<CountFn<B>>,
    kinds: HashSet<TypeId>,
    hooks: HashMap<B::Node, Hooks<B, T>>,
    /// The elements whose state rules are read on each node, besides
    /// the node's own element.
    readers: HashMap<B::Node, Vec<B::Node>>,
    /// The roots of dropped views still animating out.
    leaving: HashMap<B::Node, Leaving>,
    /// The roots of built views still animating in.
    entering: HashMap<B::Node, Entering<B::Node>>,
    /// The nodes whose transitions the next update skips.
    skipping: HashSet<B::Node>,
    /// What each node runs whenever a bound value changes, in the
    /// order they were registered.
    effects: HashMap<B::Node, Vec<EffectFn<B>>>,
    /// Structural views by id, parents before the views they build.
    slots: BTreeMap<Group, Slot<B, T>>,
    /// Each slot that has a parent, as `(parent, slot)`.
    children: BTreeSet<(Group, Group)>,
    /// The slot of each container node.
    containers: HashMap<B::Node, Group>,
    next_group: Group,
    pub(crate) rules: RuleArena,
}

impl<B: Backend, T> Default for Mounted<B, T> {
    fn default() -> Self {
        Self {
            table: TypeTable::new(),
            updates: Vec::new(),
            counts: Vec::new(),
            kinds: HashSet::new(),
            hooks: HashMap::new(),
            readers: HashMap::new(),
            leaving: HashMap::new(),
            entering: HashMap::new(),
            skipping: HashSet::new(),
            effects: HashMap::new(),
            slots: BTreeMap::new(),
            children: BTreeSet::new(),
            containers: HashMap::new(),
            next_group: 0,
            rules: RuleArena::default(),
        }
    }
}

impl<B: Backend, T: 'static> Mounted<B, T> {
    /// Keeps `element` in sync with the world as the one on `node`.
    pub(crate) fn mount<E: Element<B, T>>(
        &mut self,
        world: &mut B::World,
        node: B::Node,
        mut element: E,
        shown: E::Slots,
        mut live: Live<B, E>,
    ) {
        if self.kinds.insert(TypeId::of::<E>()) {
            self.updates.push(update_kind::<B, T, E>);
            self.counts.push(|table| table.len::<Mount<B, T, E>>());
        }
        self.hooks.insert(
            node,
            Hooks {
                mark: mark::<B, T, E>,
                remove: remove::<B, T, E>,
                refresh: refresh::<B, T, E>,
            },
        );
        // Checks often fire on their first call, which the first
        // write already covers.
        element.changed(world);
        live.changed::<T>(world);
        for on in live.other_state_nodes(node) {
            let readers = self.readers.entry(on).or_default();
            if !readers.contains(&node) {
                readers.push(node);
            }
        }
        B::on_mount(world, node);
        element.on_mounted(world, node);
        self.table.insert(
            node,
            Mount::<B, T, E> {
                element,
                live,
                shown,
                animating: false,
                dirty: false,
                marker: PhantomData,
            },
        );
    }

    /// Runs `run` at every update until `node` is unmounted. See
    /// [`Cx::effect`](crate::Cx::effect).
    pub(crate) fn add_effect(
        &mut self,
        node: B::Node,
        run: EffectFn<B>,
    ) {
        self.effects.entry(node).or_default().push(run);
    }

    /// Runs every effect whose bound value changed. A backend calls
    /// it before the rest of an update, so what an effect writes is
    /// read by that same update.
    pub fn run_effects(&mut self, world: &mut B::World) {
        for (&node, effects) in &mut self.effects {
            for run in effects {
                run(world, node);
            }
        }
    }

    /// Runs the effects of `node` whose bound value changed, and
    /// writes what changed to its element, ahead of the next update.
    /// What handles input on a node reads what the input before it
    /// wrote this way, when both are in one frame.
    pub fn refresh(
        &mut self,
        world: &mut B::World,
        theme: &T,
        node: B::Node,
    ) {
        for run in self.effects.get_mut(&node).into_iter().flatten() {
            run(world, node);
        }
        if let Some(hooks) = self.hooks.get(&node) {
            (hooks.refresh)(&mut self.table, node, world, theme);
        }
    }

    /// How many effects are stored.
    pub fn effects_len(&self) -> usize {
        self.effects.values().map(Vec::len).sum()
    }

    /// Makes the element on `node`, and every element with a state
    /// rule read on `node`, re-read at the next update, whatever
    /// their checks return.
    pub fn mark_dirty(&mut self, node: B::Node) {
        if let Some(hooks) = self.hooks.get(&node) {
            (hooks.mark)(&mut self.table, node);
        }
        let Some(readers) = self.readers.get_mut(&node) else {
            return;
        };
        // Readers rebuilt away since are dropped here.
        readers.retain(|reader| self.hooks.contains_key(reader));
        for &reader in readers.iter() {
            (self.hooks[&reader].mark)(&mut self.table, reader);
        }
    }

    /// Has the next [`update_elements`](Self::update_elements) skip
    /// the transitions on `node`, as [`Tick::reduced_motion`] does on
    /// every node: what changes there is written at once, and what is
    /// transitioning or animating in or out finishes.
    pub fn skip_transitions(&mut self, node: B::Node) {
        self.skipping.insert(node);
    }

    /// Drops the element on `node`, and the structural view whose
    /// container it is.
    pub fn unmount(&mut self, node: B::Node) {
        if let Some(hooks) = self.hooks.remove(&node) {
            (hooks.remove)(&mut self.table, node);
        }
        self.readers.remove(&node);
        self.leaving.remove(&node);
        self.entering.remove(&node);
        self.effects.remove(&node);
        if let Some(id) = self.containers.remove(&node) {
            let mut groups = vec![id];
            if let Some(slot) = self.slots.remove(&id) {
                self.release_slot(id, slot, &mut groups);
            }
            for group in groups {
                self.drop_group(group);
            }
        }
    }

    /// Removes the view whose root is `node`: animated out over
    /// `curve` when there is one, despawned at once otherwise.
    /// Whether it is animating out.
    pub(crate) fn leave(
        &mut self,
        world: &mut B::World,
        node: B::Node,
        curve: Option<Curve>,
    ) -> bool {
        let arriving = self.entering.remove(&node);
        // A view still held was never visible.
        let visible = arriving.as_ref().is_none_or(|a| a.expanding);
        let Some(curve) = curve.filter(|_| visible) else {
            B::despawn(world, node);
            return false;
        };
        B::leave(world, node);
        // A view that left while animating in is already invisible,
        // and collapses from the space it had expanded to.
        let from = arriving.map(|arriving| {
            1.0 - (arriving.curve.ease)(fraction(
                arriving.elapsed,
                arriving.curve.duration,
            ))
        });
        self.leaving.insert(
            node,
            Leaving {
                curve,
                elapsed: Duration::ZERO,
                collapsing: from.is_some(),
                from: from.unwrap_or(0.0),
            },
        );
        true
    }

    /// Whether `node` is the root of a view still animating out.
    pub fn is_leaving(&self, node: B::Node) -> bool {
        self.leaving.contains_key(&node)
    }

    /// Animates in the view whose root is `node`, just built, over
    /// `curve`: held out of the layout until the views in `after`,
    /// which left in its place, are gone, then its space expands.
    /// Without a curve it is left whole.
    pub(crate) fn enter(
        &mut self,
        world: &mut B::World,
        node: B::Node,
        after: &[B::Node],
        curve: Option<Curve>,
    ) {
        let Some(curve) = curve else {
            return;
        };
        B::hold(world, node);
        self.entering.insert(
            node,
            Entering {
                curve,
                elapsed: Duration::ZERO,
                after: after.to_vec(),
                laid_out: false,
                expanding: false,
            },
        );
    }

    /// Whether `node` is the root of a view still animating in.
    pub fn is_entering(&self, node: B::Node) -> bool {
        self.entering.contains_key(&node)
    }

    /// Advances every leaving view by `tick`.
    fn update_leaving(&mut self, world: &mut B::World, tick: Tick) {
        let skipping = &self.skipping;
        self.leaving.retain(|&node, leaving| {
            let duration = leaving.curve.duration;
            leaving.elapsed += tick.delta;
            if tick.reduced_motion || skipping.contains(&node) {
                B::despawn(world, node);
                return false;
            }
            if !leaving.collapsing {
                if leaving.elapsed < duration {
                    return true;
                }
                // The remainder of the tick advances the collapse.
                leaving.collapsing = true;
                leaving.elapsed -= duration;
                B::collapse(world, node, 0.0);
            }
            if leaving.elapsed >= duration {
                B::collapse(world, node, 1.0);
                B::despawn(world, node);
                return false;
            }
            let eased = (leaving.curve.ease)(fraction(
                leaving.elapsed,
                duration,
            ));
            let progress =
                leaving.from + (1.0 - leaving.from) * eased;
            B::collapse(world, node, progress);
            true
        });
    }

    /// Advances every view animating in by `tick`.
    fn update_entering(&mut self, world: &mut B::World, tick: Tick) {
        let (leaving, skipping) = (&self.leaving, &self.skipping);
        self.entering.retain(|&node, arriving| {
            if tick.reduced_motion || skipping.contains(&node) {
                B::release(world, node);
                return false;
            }
            if !arriving.expanding {
                // The first tick is the one that built it, before any
                // layout could run.
                if !core::mem::replace(&mut arriving.laid_out, true)
                    || arriving
                        .after
                        .iter()
                        .any(|gone| leaving.contains_key(gone))
                {
                    return true;
                }
                arriving.expanding = true;
                B::collapse(world, node, 1.0);
                return true;
            }
            arriving.elapsed += tick.delta;
            let duration = arriving.curve.duration;
            if arriving.elapsed >= duration {
                B::collapse(world, node, 0.0);
                B::release(world, node);
                return false;
            }
            let eased = (arriving.curve.ease)(fraction(
                arriving.elapsed,
                duration,
            ));
            B::collapse(world, node, 1.0 - eased);
            true
        });
    }

    /// A group for structural views built together.
    pub(crate) fn new_group(&mut self) -> Group {
        self.next_group += 1;
        self.next_group
    }

    /// Registers `structure` as the one with `container`, under the
    /// group `id` that `new_group` returned.
    pub(crate) fn register(
        &mut self,
        id: Group,
        parent: Option<Group>,
        container: B::Node,
        structure: Box<dyn Structure<B, T>>,
    ) {
        self.containers.insert(container, id);
        if let Some(parent) = parent {
            self.children.insert((parent, id));
        }
        self.slots.insert(
            id,
            Slot {
                parent,
                container,
                structure,
            },
        );
    }

    /// Drops every structural view built in `group`, and in the
    /// groups those made.
    pub(crate) fn drop_group(&mut self, group: Group) {
        let mut to_drop = vec![group];
        let mut next = 0;
        while let Some(&group) = to_drop.get(next) {
            next += 1;
            while let Some(&child) = self
                .children
                .range((group, Group::MIN)..=(group, Group::MAX))
                .next()
            {
                self.children.remove(&child);
                let (_, id) = child;
                if let Some(slot) = self.slots.remove(&id) {
                    self.release_slot(id, slot, &mut to_drop);
                }
                to_drop.push(id);
            }
        }
    }

    /// Releases what `slot` holds, and adds the groups it built
    /// views in to `dead`, for those to be dropped too.
    fn release_slot(
        &mut self,
        id: Group,
        mut slot: Slot<B, T>,
        dead: &mut Vec<Group>,
    ) {
        self.containers.remove(&slot.container);
        if let Some(parent) = slot.parent {
            self.children.remove(&(parent, id));
        }
        slot.structure.release(&mut self.rules);
        slot.structure.groups(dead);
    }

    /// Rebuilds what the world's changes require, in every `keyed`
    /// and `each` view. Views they build are checked from the next
    /// update on. A view whose container was despawned, even by what
    /// a rebuild before it triggered, is dropped instead.
    pub fn update_structure(
        &mut self,
        world: &mut B::World,
        theme: &T,
    ) {
        let ids = self.slots.keys().copied().collect::<Vec<_>>();
        for id in ids {
            // Gone when the rebuild of a view before it dropped it.
            let Some(mut slot) = self.slots.remove(&id) else {
                continue;
            };
            if !B::is_spawned(world, slot.container) {
                let container = slot.container;
                self.slots.insert(id, slot);
                self.unmount(container);
                continue;
            }
            slot.structure.update(id, world, theme, self);
            self.slots.insert(id, slot);
        }
    }

    /// Writes what changed to every mounted element that reports a
    /// change or is marked dirty, and advances every transition in
    /// progress. Returns whether anything still moves: a prop
    /// transitioning, or a view animating in or out. While nothing
    /// does, a backend need not update again until the world changes.
    pub fn update_elements(
        &mut self,
        world: &mut B::World,
        theme: &T,
        tick: Tick,
    ) -> bool {
        let mut animating = false;
        for update in &self.updates {
            animating |= update(
                &mut self.table,
                world,
                theme,
                tick,
                &self.skipping,
            );
        }
        self.update_leaving(world, tick);
        self.update_entering(world, tick);
        self.skipping.clear();
        animating
            || !self.leaving.is_empty()
            || !self.entering.is_empty()
    }

    /// The rules stored for the scopes and captures alive.
    pub fn rules(&self) -> &RuleArena {
        &self.rules
    }

    /// How many `keyed` and `each` views are registered.
    pub fn structure_len(&self) -> usize {
        self.slots.len()
    }

    pub fn len(&self) -> usize {
        self.counts.iter().map(|count| count(&self.table)).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

struct Mount<B: Backend, T, E: Element<B, T>> {
    element: E,
    live: Live<B, E>,
    /// Each prop's value as written, and the value it is
    /// transitioning to.
    shown: E::Slots,
    /// Whether any prop is still transitioning.
    animating: bool,
    /// Whether to re-read at the next update whatever the checks
    /// return.
    dirty: bool,
    marker: PhantomData<fn() -> (B, T)>,
}

fn update_kind<B: Backend, T: 'static, E: Element<B, T>>(
    table: &mut TypeTable<B::Node>,
    world: &mut B::World,
    theme: &T,
    tick: Tick,
    skipping: &HashSet<B::Node>,
) -> bool {
    let mut animating = false;
    for (&node, mount) in table.iter_mut::<Mount<B, T, E>>() {
        let tick = Tick {
            reduced_motion: tick.reduced_motion
                || skipping.contains(&node),
            ..tick
        };
        mount.update(world, node, theme, tick);
        animating |= mount.animating;
    }
    animating
}

fn mark<B: Backend, T: 'static, E: Element<B, T>>(
    table: &mut TypeTable<B::Node>,
    node: B::Node,
) {
    if let Some(mount) = table.get_mut::<Mount<B, T, E>>(&node) {
        mount.dirty = true;
    }
}

fn refresh<B: Backend, T: 'static, E: Element<B, T>>(
    table: &mut TypeTable<B::Node>,
    node: B::Node,
    world: &mut B::World,
    theme: &T,
) {
    if let Some(mount) = table.get_mut::<Mount<B, T, E>>(&node) {
        mount.update(world, node, theme, Tick::default());
    }
}

fn remove<B: Backend, T: 'static, E: Element<B, T>>(
    table: &mut TypeTable<B::Node>,
    node: B::Node,
) {
    table.remove::<Mount<B, T, E>>(&node);
}

impl<B: Backend, T, E: Element<B, T>> Mount<B, T, E> {
    fn update(
        &mut self,
        world: &mut B::World,
        node: B::Node,
        theme: &T,
        tick: Tick,
    ) {
        let mut dirty = self.element.changed(world)
            | self.live.changed::<T>(world);
        if core::mem::take(&mut self.dirty) {
            // A state changed: only props a state rule sets can
            // differ. Marked for any other reason, every prop is
            // re-read.
            dirty |= match self.live.layered::<T>() {
                0 => u64::MAX,
                layered => layered,
            };
        }
        if dirty == 0 && !self.animating {
            return;
        }
        self.animating = self.live.update(
            &mut self.element,
            &mut self.shown,
            dirty,
            world,
            node,
            theme,
            tick,
        );
    }
}
