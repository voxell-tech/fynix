//! `keyed` and `each` against the fake backend.

use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::format;
use std::string::{String, ToString};
use std::sync::Arc;
use std::vec::Vec;

use super::{
    Fake, Frame, Text, TextCursor, Ui, Warm, World, text, watch, wrap,
};
use crate::{
    AnyView, Backend, Cx, Each, Keyed, Styled, View, ViewExt, each,
    keyed,
};

impl World {
    fn set_pick(&mut self, pick: u32) {
        self.key = pick;
        self.version += 1;
    }

    fn set_list(&mut self, list: &[u32]) {
        self.list = list.to_vec();
        self.version += 1;
    }
}

/// A text of the world's `key`, built again when it changes.
fn picked() -> Keyed<Fake, Warm, u32> {
    keyed(watch(|world: &World| world.key), |&pick| {
        text(pick.to_string()).boxed()
    })
}

/// The one child of a `keyed` container.
fn only_child(ui: &Ui<Warm>, container: usize) -> usize {
    let [child] = ui.world.children(container)[..] else {
        panic!("one child");
    };
    child
}

/// The texts of the nodes under `container`, in order.
fn texts(ui: &Ui<Warm>, container: usize) -> Vec<String> {
    ui.world
        .children(container)
        .into_iter()
        .map(|node| ui.world.node(node).text.clone())
        .collect()
}

/// A composite that scopes a rule over its content.
struct Panel(AnyView<Fake, Warm>);

impl View<Fake, Warm> for Panel {
    fn build(self, cx: &mut Cx<'_, Fake, Warm>) -> usize {
        let root = cx.spawn();
        cx.under(root, |cx| {
            cx.scope(|cx| {
                cx.set::<Text>(|t, _| t.size(30.0));
                cx.build(self.0);
            });
        });
        root
    }
}

#[test]
fn a_keyed_view_rebuilds_when_its_key_changes() {
    let mut ui = Ui::new(Warm);
    let [container] = ui.under(|cx| {
        cx.build(picked());
    })[..] else {
        panic!("a container");
    };
    let old = only_child(&ui, container);

    ui.world.set_pick(1);
    ui.update(Duration::ZERO, false);

    assert!(!ui.world.is_alive(old));
    assert_eq!(texts(&ui, container), ["1"]);
}

#[test]
fn a_keyed_view_does_not_rebuild_for_an_equal_key() {
    let mut ui = Ui::new(Warm);
    let [container] = ui.under(|cx| {
        cx.build(picked());
    })[..] else {
        panic!("a container");
    };
    let child = only_child(&ui, container);

    // The check reports a change on any change of the world, and the
    // key stays the same.
    ui.world.set(9);
    ui.update(Duration::ZERO, false);

    assert_eq!(only_child(&ui, container), child);
    assert!(ui.world.despawned.is_empty());
}

#[test]
fn a_set_rule_outside_a_keyed_view_applies_to_what_it_rebuilds() {
    let mut ui = Ui::new(Warm);
    let [container] = ui.under(|cx| {
        cx.set::<Text>(|t, _| t.size(20.0));
        cx.show::<Text>(wrap("shown"));
        cx.build(picked());
    })[..] else {
        panic!("a container");
    };

    ui.world.set_pick(1);
    ui.update(Duration::ZERO, false);

    let wrapper = only_child(&ui, container);
    assert_eq!(texts(&ui, container), ["shown"], "show rules too");
    let child = ui.world.node(only_child(&ui, wrapper));
    assert_eq!(child.size, 20.0);
    assert_eq!(child.text, "1");
}

#[test]
fn a_show_set_rule_of_a_container_applies_to_a_rebuild() {
    let mut ui = Ui::new(Warm);
    let [container] = ui.under(|cx| {
        cx.show_set::<Frame, Text>(|t, _| t.size(30.0));
        cx.build(picked().within(Frame::unset()));
    })[..] else {
        panic!("a container");
    };

    ui.world.set_pick(1);
    ui.update(Duration::ZERO, false);

    assert_eq!(ui.world.node(only_child(&ui, container)).size, 30.0);
}

#[test]
fn a_scoped_rule_of_an_enclosing_composite_applies_to_a_rebuild() {
    let mut ui = Ui::new(Warm);
    let [panel, loose] = ui.under(|cx| {
        cx.build(Panel(picked().boxed()));
        cx.build(text("loose"));
    })[..] else {
        panic!("a panel and a text");
    };
    let container = only_child(&ui, panel);

    ui.world.set_pick(1);
    ui.update(Duration::ZERO, false);

    assert_eq!(ui.world.node(only_child(&ui, container)).size, 30.0);
    assert_eq!(ui.world.node(loose).size, 14.0, "outside the panel");
}

#[test]
fn rebuilding_a_keyed_view_does_not_grow_the_rule_arena() {
    let mut ui = Ui::new(Warm);
    let [container] = ui.under(|cx| {
        cx.set::<Text>(|t, _| t.size(20.0));
        cx.build(keyed(watch(|world: &World| world.key), |&pick| {
            AnyView::new(move |cx: &mut Cx<'_, Fake, Warm>| {
                cx.set::<Text>(|t, _| t.size(40.0));
                cx.show::<Text>(wrap("shown"));
                cx.show_set::<Text, Text>(|t, _| t.size(41.0));
                cx.scope(|cx| {
                    cx.set_field(Text::cursor().size(), 42.0);
                    cx.build(text(pick.to_string()))
                })
            })
        }));
    })[..] else {
        panic!("a container");
    };
    let built = ui.mounted.rules().len();
    assert_eq!(built, 1, "only the rule outside is kept");

    for pick in 1..=100 {
        ui.world.set_pick(pick);
        ui.update(Duration::ZERO, false);
        assert_eq!(ui.mounted.rules().len(), built);
    }
    let wrapper = only_child(&ui, container);
    assert_eq!(texts(&ui, container), ["shown"]);
    assert_eq!(texts(&ui, wrapper), ["100"]);

    ui.mounted.unmount(container);
    assert!(ui.mounted.rules().is_empty(), "released with its view");
    assert_eq!(ui.mounted.structure_len(), 0);
}

#[test]
fn a_nested_keyed_view_rebuilds_on_its_own_and_with_its_outer() {
    let mut ui = Ui::new(Warm);
    let [outer] = ui.under(|cx| {
        cx.build(keyed(watch(|world: &World| world.key), |&pick| {
            keyed(watch(|world: &World| world.count), move |&count| {
                text(format!("{pick}:{count}")).boxed()
            })
            .boxed()
        }));
    })[..] else {
        panic!("a container");
    };
    let inner = only_child(&ui, outer);
    assert_eq!(texts(&ui, inner), ["0:0"]);
    assert_eq!(ui.mounted.structure_len(), 2);

    ui.world.set(1);
    ui.update(Duration::ZERO, false);
    assert_eq!(texts(&ui, inner), ["0:1"]);

    // Both change at once: the outer removes the inner before it
    // updates.
    ui.world.set(2);
    ui.world.set_pick(5);
    ui.update(Duration::ZERO, false);
    assert!(!ui.world.is_alive(inner));
    let inner = only_child(&ui, outer);
    assert_eq!(texts(&ui, inner), ["5:2"]);
    assert_eq!(ui.mounted.structure_len(), 2);

    ui.world.set(3);
    ui.update(Duration::ZERO, false);
    assert_eq!(texts(&ui, inner), ["5:3"]);
}

/// A text per number in the world's list, matched by the number.
fn listed() -> Each<Fake, Warm, u32, u32> {
    each(
        watch(|world: &World| world.list.clone()),
        |&id| id,
        |&id| text(id.to_string()).boxed(),
    )
}

/// An `each` over `list` under a root, and its container.
fn list_ui(list: &[u32]) -> (Ui<Warm>, usize) {
    let mut ui = Ui::new(Warm);
    ui.world.set_list(list);
    let [container] = ui.under(|cx| {
        cx.set::<Text>(|t, _| t.size(20.0));
        cx.build(listed());
    })[..] else {
        panic!("a container");
    };
    (ui, container)
}

#[test]
fn an_each_view_removes_items_whose_key_was_removed() {
    let (mut ui, container) = list_ui(&[1, 2, 3]);
    let second = ui.world.children(container)[1];

    ui.world.set_list(&[1, 3]);
    ui.update(Duration::ZERO, false);

    assert_eq!(texts(&ui, container), ["1", "3"]);
    assert!(!ui.world.is_alive(second));
}

#[test]
fn an_each_view_reorders_its_children() {
    let (mut ui, container) = list_ui(&[1, 2, 3]);

    ui.world.set_list(&[3, 1, 2]);
    ui.update(Duration::ZERO, false);
    assert_eq!(texts(&ui, container), ["3", "1", "2"]);

    ui.world.set_list(&[2, 1, 3, 4]);
    ui.update(Duration::ZERO, false);
    assert_eq!(texts(&ui, container), ["2", "1", "3", "4"]);
}

#[test]
fn an_each_view_keeps_the_node_of_a_kept_key() {
    let (mut ui, container) = list_ui(&[1, 2, 3]);
    let [one, _, three] = ui.world.children(container)[..] else {
        panic!("three rows");
    };

    ui.world.set_list(&[3, 4, 1]);
    ui.update(Duration::ZERO, false);

    let [now_three, _, now_one] = ui.world.children(container)[..]
    else {
        panic!("three rows");
    };
    assert_eq!((now_one, now_three), (one, three));
}

#[test]
fn an_each_view_builds_new_items_under_the_captured_rules() {
    let (mut ui, container) = list_ui(&[1]);

    ui.world.set_list(&[1, 2]);
    ui.update(Duration::ZERO, false);

    let new = ui.world.children(container)[1];
    assert_eq!(ui.world.node(new).size, 20.0);
}

#[test]
fn an_each_view_does_not_grow_the_rule_arena() {
    let (mut ui, container) = list_ui(&[1]);
    let built = ui.mounted.rules().len();

    for round in 0..100 {
        ui.world.set_list(&[round, round + 1]);
        ui.update(Duration::ZERO, false);
    }

    assert_eq!(ui.mounted.rules().len(), built);
    ui.mounted.unmount(container);
    assert!(ui.mounted.rules().is_empty());
}

/// A `keyed` on the world's key containing an `each` over its list,
/// each row a `keyed` on the world's count.
fn rows_of_keyed() -> Keyed<Fake, Warm, u32> {
    keyed(watch(|world: &World| world.key), |_| {
        each(
            watch(|world: &World| world.list.clone()),
            |&id| id,
            |_| {
                keyed(watch(|world: &World| world.count), |&count| {
                    text(count.to_string()).boxed()
                })
                .boxed()
            },
        )
        .boxed()
    })
}

#[test]
fn a_removed_each_unmounts_the_structure_in_its_rows() {
    let mut ui = Ui::new(Warm);
    ui.world.set_list(&[1, 2]);
    ui.build(rows_of_keyed());
    // The outer keyed, the each, and a keyed per row.
    assert_eq!(ui.mounted.structure_len(), 4);

    // Both keys change in one update. An old row's view left behind
    // would rebuild in that same pass, into a node that is gone.
    ui.world.set_pick(1);
    ui.world.set(7);
    ui.update(Duration::ZERO, false);

    assert_eq!(
        ui.mounted.structure_len(),
        4,
        "the old rows' views are gone, not kept beside the new"
    );
}

#[test]
fn an_unmounted_each_unmounts_the_structure_in_its_rows() {
    let mut ui = Ui::new(Warm);
    ui.world.set_list(&[1, 2]);
    let container = ui.build(each(
        watch(|world: &World| world.list.clone()),
        |&id| id,
        |_| picked().boxed(),
    ));
    assert_eq!(ui.mounted.structure_len(), 3);

    ui.mounted.unmount(container);

    assert_eq!(ui.mounted.structure_len(), 0);
}

#[test]
fn a_keyed_view_despawned_by_an_earlier_rebuild_is_dropped() {
    let mut ui = Ui::new(Warm);
    let other = Arc::new(AtomicUsize::new(0));
    let despawn_target = other.clone();
    // Its rebuild despawns another mount's tree, as an observer of
    // the view it replaced would.
    ui.build(keyed(watch(|world: &World| world.key), move |&pick| {
        let despawn_target = despawn_target.clone();
        AnyView::new(move |cx: &mut Cx<'_, Fake, Warm>| {
            if pick != 0 {
                Fake::despawn(
                    cx.world,
                    despawn_target.load(Ordering::Relaxed),
                );
            }
            cx.build(text(pick.to_string()))
        })
    }));
    let root =
        ui.build(AnyView::new(|cx: &mut Cx<'_, Fake, Warm>| {
            let root = cx.spawn();
            cx.under(root, |cx| {
                cx.build(picked());
            });
            root
        }));
    other.store(root, Ordering::Relaxed);

    ui.world.set_pick(1);
    ui.update(Duration::ZERO, false);

    assert_eq!(ui.mounted.structure_len(), 1);
}

#[test]
fn an_each_view_keeps_a_node_per_repeated_key_when_reordered() {
    let (mut ui, container) = list_ui(&[1, 2, 1, 3]);
    let mut nodes = ui.world.children(container);

    ui.world.set_list(&[3, 1, 2, 1]);
    ui.update(Duration::ZERO, false);

    assert_eq!(texts(&ui, container), ["3", "1", "2", "1"]);
    let mut after = ui.world.children(container);
    nodes.sort_unstable();
    after.sort_unstable();
    assert_eq!(after, nodes);
}
