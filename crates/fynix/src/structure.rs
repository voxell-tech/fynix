//! Views that build and remove parts of the tree after the first
//! build: [`keyed`] and [`each`].

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem;

use crate::backend::Backend;
use crate::cx::Cx;
use crate::mounted::{Group, Mounted, Structure};
use crate::prop::Signal;
use crate::rules::{RuleArena, ScopeEntry};
use crate::transition::Curve;
use crate::view::{AnyView, View};

/// How a structural view builds one part of its content.
type BuildFn<B, T, K> =
    dyn Fn(&K) -> AnyView<B, T> + Send + Sync + 'static;

/// Selects from the theme `T` the curve a structural view's parts
/// enter and leave over.
type Presence<T> = fn(&T) -> Curve;

/// The curve `presence` selects from `theme`, if there is one.
fn curve_of<T>(
    presence: Option<Presence<T>>,
    theme: &T,
) -> Option<Curve> {
    presence.map(|select_curve| select_curve(theme))
}

/// Builds with `group` as the owner of the structural views made,
/// in a scope of its own, under `container`.
fn build_in<B: Backend, T: 'static>(
    cx: &mut Cx<'_, B, T>,
    container: B::Node,
    group: Group,
    view: AnyView<B, T>,
) -> B::Node {
    let outer = cx.owner();
    cx.set_owner(Some(group));
    let built =
        cx.scope(|cx| cx.under(container, |cx| view.build(cx)));
    cx.set_owner(outer);
    built
}

/// Builds the container a structural view builds its parts under:
/// `within`, or a bare node, whose layout is the backend's default.
fn container<B: Backend, T: 'static>(
    cx: &mut Cx<'_, B, T>,
    within: Option<AnyView<B, T>>,
) -> B::Node {
    match within {
        Some(view) => cx.build(view),
        None => cx.spawn(),
    }
}

/// A view that builds again under the same node whenever its key
/// changes to a different value. See [`keyed`].
pub struct Keyed<B: Backend, T, K> {
    key: Signal<B::World, K>,
    build: Box<BuildFn<B, T, K>>,
    within: Option<AnyView<B, T>>,
    presence: Option<Presence<T>>,
}

impl<B: Backend, T, K> Keyed<B, T, K> {
    /// This, with its view built under the root of `container`, a
    /// view with nothing under it, instead of under a bare node:
    /// for setting the container's layout.
    pub fn within(
        mut self,
        container: impl View<B, T> + 'static,
    ) -> Self {
        self.within =
            Some(AnyView::new(move |cx| container.build(cx)));
        self
    }
}

impl<B: Backend, T, K> Keyed<B, T, K> {
    /// This, swapping its views over the curve `select_curve` selects
    /// from the theme, such as `T::expand`, instead of at once.
    pub fn presence(mut self, select_curve: fn(&T) -> Curve) -> Self {
        self.presence = Some(select_curve);
        self
    }
}

/// A view of `build(&key)`, built again when the key signal reports a
/// change and the key differs from the last one.
///
/// The old view is dropped and the new one built under the same
/// container node, so the view keeps its place among its siblings.
/// Rules in force where the `keyed` is built apply in every build.
///
/// The swap is at once, whatever the views' transitions, unless
/// [`Keyed::presence`] sets a curve. Then it is a sequence: the old
/// view animates out and its space collapses, then the new view's
/// space expands, then it animates in. See [`Backend::hold`].
/// [`Tick::reduced_motion`](crate::Tick::reduced_motion) skips every
/// step.
pub fn keyed<B, T, K>(
    key: Signal<B::World, K>,
    build: impl Fn(&K) -> AnyView<B, T> + Send + Sync + 'static,
) -> Keyed<B, T, K>
where
    B: Backend,
    K: PartialEq + Clone + Send + Sync + 'static,
{
    Keyed {
        key,
        build: Box::new(build),
        within: None,
        presence: None,
    }
}

impl<B, T, K> View<B, T> for Keyed<B, T, K>
where
    B: Backend,
    T: 'static,
    K: PartialEq + Clone + Send + Sync + 'static,
{
    fn build(mut self, cx: &mut Cx<'_, B, T>) -> B::Node {
        let container = container(cx, self.within.take());
        let parent = cx.owner();
        let id = cx.mounted().new_group();
        // Under the container, for the show-set rules it holds.
        let capture = cx.under(container, Cx::capture);
        let last = self.key.get(cx.world);
        // The first check returns true for any source, and the build
        // already reflects it.
        self.key.changed(cx.world);
        let view = (self.build)(&last);
        let child = build_in(cx, container, id, view);
        cx.mounted().register(
            id,
            parent,
            container,
            Box::new(KeyedEntry {
                key: self.key,
                build: self.build,
                presence: self.presence,
                last,
                container,
                child,
                capture,
            }),
        );
        container
    }
}

struct KeyedEntry<B: Backend, T, K> {
    key: Signal<B::World, K>,
    build: Box<BuildFn<B, T, K>>,
    presence: Option<Presence<T>>,
    last: K,
    container: B::Node,
    child: B::Node,
    capture: Vec<ScopeEntry<B>>,
}

impl<B, T, K> Structure<B, T> for KeyedEntry<B, T, K>
where
    B: Backend,
    T: 'static,
    K: PartialEq + Clone + Send + Sync + 'static,
{
    fn update(
        &mut self,
        id: Group,
        world: &mut B::World,
        theme: &T,
        mounted: &mut Mounted<B, T>,
    ) {
        if !self.key.changed(world) {
            return;
        }
        let next = self.key.get(world);
        if next == self.last {
            return;
        }
        let curve = curve_of(self.presence, theme);
        let old = self.child;
        let leaving = mounted.leave(world, old, curve).then_some(old);
        mounted.drop_group(id);
        let mut cx = Cx::from_capture(
            world,
            theme,
            mounted,
            &self.capture,
            id,
        );
        let view = (self.build)(&next);
        self.child = build_in(&mut cx, self.container, id, view);
        drop(cx);
        mounted.enter(world, self.child, leaving.as_slice(), curve);
        self.last = next;
    }

    fn release(&mut self, rules: &mut RuleArena) {
        for entry in self.capture.drain(..) {
            rules.release(entry.key);
        }
    }
}

/// One view per item under a container node, kept while its key is in
/// the list. See [`each`].
pub struct Each<B: Backend, T, I, K> {
    items: Signal<B::World, Vec<I>>,
    key: fn(&I) -> K,
    build: Box<BuildFn<B, T, I>>,
    within: Option<AnyView<B, T>>,
    presence: Option<Presence<T>>,
}

impl<B: Backend, T, I, K> Each<B, T, I, K> {
    /// This, with its items built under the root of `container`, a
    /// view with nothing under it, instead of under a bare node: for
    /// setting the container's layout.
    pub fn within(
        mut self,
        container: impl View<B, T> + 'static,
    ) -> Self {
        self.within =
            Some(AnyView::new(move |cx| container.build(cx)));
        self
    }
}

impl<B: Backend, T, I, K> Each<B, T, I, K> {
    /// This, animating rows in and out over the curve `select_curve`
    /// selects from the theme, such as `T::expand`, instead of at
    /// once.
    pub fn presence(mut self, select_curve: fn(&T) -> Curve) -> Self {
        self.presence = Some(select_curve);
        self
    }
}

/// One view of `build(&item)` per item, matched by `key` when the
/// list changes.
///
/// A key removed from the list has its node removed. A new key is
/// built, under the rules in force where the `each` is built. A key
/// that stays keeps its node, so its state, focus and transitions
/// survive, and the container's children are reordered to match the
/// list.
///
/// Rows are added and removed at once, whatever their transitions,
/// unless [`Each::presence`] sets a curve. Then a removed row
/// animates out and its space collapses, and a new row expands its
/// space and then animates in, after the rows removed in the same
/// update are gone. The first build is not animated, and
/// [`Tick::reduced_motion`](crate::Tick::reduced_motion) skips every
/// step.
///
/// A kept item is not built again when its data changes. Whatever
/// should track the data has to be a bound prop.
pub fn each<B, T, I, K>(
    items: Signal<B::World, Vec<I>>,
    key: fn(&I) -> K,
    build: impl Fn(&I) -> AnyView<B, T> + Send + Sync + 'static,
) -> Each<B, T, I, K>
where
    B: Backend,
    K: PartialEq + Clone + Send + Sync + 'static,
{
    Each {
        items,
        key,
        build: Box::new(build),
        within: None,
        presence: None,
    }
}

/// One item's node, and the group of structural views it built.
struct Row<B: Backend, K> {
    key: K,
    node: B::Node,
    group: Group,
}

impl<B, T, I, K> View<B, T> for Each<B, T, I, K>
where
    B: Backend,
    T: 'static,
    I: 'static,
    K: PartialEq + Clone + Send + Sync + 'static,
{
    fn build(mut self, cx: &mut Cx<'_, B, T>) -> B::Node {
        let container = container(cx, self.within.take());
        let parent = cx.owner();
        let id = cx.mounted().new_group();
        // Under the container, for the show-set rules it holds.
        let capture = cx.under(container, Cx::capture);
        let items = self.items.get(cx.world);
        self.items.changed(cx.world);
        let mut rows = Vec::with_capacity(items.len());
        for item in &items {
            let group = cx.mounted().new_group();
            let view = (self.build)(item);
            let node = build_in(cx, container, group, view);
            rows.push(Row::<B, K> {
                key: (self.key)(item),
                node,
                group,
            });
        }
        cx.mounted().register(
            id,
            parent,
            container,
            Box::new(EachEntry {
                items: self.items,
                key: self.key,
                build: self.build,
                presence: self.presence,
                container,
                child_order: rows
                    .iter()
                    .map(|row| row.node)
                    .collect(),
                rows,
                capture,
            }),
        );
        container
    }
}

struct EachEntry<B: Backend, T, I, K> {
    items: Signal<B::World, Vec<I>>,
    key: fn(&I) -> K,
    build: Box<BuildFn<B, T, I>>,
    presence: Option<Presence<T>>,
    container: B::Node,
    rows: Vec<Row<B, K>>,
    /// The container's children as last ordered: the rows, and the
    /// rows animating out where they were.
    child_order: Vec<B::Node>,
    capture: Vec<ScopeEntry<B>>,
}

/// `live` in its order, with each node of `before` for which
/// `leaving` returns true inserted after the node it followed there.
fn merge_leaving<N: Copy + PartialEq>(
    before: &[N],
    mut live: Vec<N>,
    leaving: impl Fn(N) -> bool,
) -> Vec<N> {
    if !before.iter().any(|&node| leaving(node)) {
        return live;
    }
    let mut anchor = None;
    for &node in before {
        if leaving(node) {
            let at = anchor
                .and_then(|anchor| {
                    live.iter().position(|&shown| shown == anchor)
                })
                .map_or(0, |at| at + 1);
            live.insert(at, node);
            anchor = Some(node);
        } else if live.contains(&node) {
            anchor = Some(node);
        }
    }
    live
}

impl<B, T, I, K> Structure<B, T> for EachEntry<B, T, I, K>
where
    B: Backend,
    T: 'static,
    I: 'static,
    K: PartialEq + Clone + Send + Sync + 'static,
{
    fn update(
        &mut self,
        id: Group,
        world: &mut B::World,
        theme: &T,
        mounted: &mut Mounted<B, T>,
    ) {
        if !self.items.changed(world) {
            return;
        }
        let items = self.items.get(world);
        let curve = curve_of(self.presence, theme);
        // Rows still animating out keep their place among the rest.
        let leaving_now = self
            .child_order
            .iter()
            .filter(|&&node| mounted.is_leaving(node))
            .count();
        // Only rows and rows animating out are ever ordered, so a
        // node is stale only when the counts differ.
        if self.child_order.len() != self.rows.len() + leaving_now {
            self.child_order.retain(|&node| {
                mounted.is_leaving(node)
                    || self.rows.iter().any(|row| row.node == node)
            });
        }
        let before = self.child_order.clone();

        // Keys may repeat, so each old row is matched at most once.
        let mut old = mem::take(&mut self.rows)
            .into_iter()
            .map(Some)
            .collect::<Vec<_>>();
        // The search starts after the last match, so a list in the
        // same order matches in linear time.
        let mut next = 0;
        let matched = items
            .iter()
            .map(|item| {
                let key = (self.key)(item);
                let is_match = |row: &Option<Row<B, K>>| {
                    row.as_ref().is_some_and(|row| row.key == key)
                };
                let at = old[next..]
                    .iter()
                    .position(is_match)
                    .map(|at| at + next)
                    .or_else(|| {
                        old[..next].iter().position(is_match)
                    })?;
                next = at + 1;
                old[at].take()
            })
            .collect::<Vec<_>>();
        let mut leaving = Vec::new();
        for row in old.into_iter().flatten() {
            if mounted.leave(world, row.node, curve) {
                leaving.push(row.node);
            }
            mounted.drop_group(row.group);
        }

        let mut cx = matched.iter().any(Option::is_none).then(|| {
            Cx::from_capture(world, theme, mounted, &self.capture, id)
        });
        let mut rows = Vec::with_capacity(items.len());
        let mut built = Vec::new();
        for (item, kept) in items.iter().zip(matched) {
            rows.push(match (kept, cx.as_mut()) {
                (Some(row), _) => row,
                (None, Some(cx)) => {
                    let group = cx.mounted().new_group();
                    let view = (self.build)(item);
                    let node =
                        build_in(cx, self.container, group, view);
                    built.push(node);
                    Row {
                        key: (self.key)(item),
                        node,
                        group,
                    }
                }
                (None, None) => continue,
            });
        }
        drop(cx);
        for node in built {
            mounted.enter(world, node, &leaving, curve);
        }

        let live =
            rows.iter().map(|row| row.node).collect::<Vec<_>>();
        let after = merge_leaving(&before, live, |node| {
            mounted.is_leaving(node)
        });
        if after != before {
            B::reorder(world, self.container, &after);
        }
        self.child_order = after;
        self.rows = rows;
    }

    fn release(&mut self, rules: &mut RuleArena) {
        for entry in self.capture.drain(..) {
            rules.release(entry.key);
        }
    }

    fn groups(&self, groups: &mut Vec<Group>) {
        groups.extend(self.rows.iter().map(|row| row.group));
    }
}
