//! State rules, root and default rules, and transition rules against
//! the fake backend.

use core::time::Duration;
use std::string::ToString;

use super::{Active, Fake, Text, Ui, Warm, World, text, watch};
use crate::{AnyView, Cx, Prop, ScopedExt, View, ViewExt, keyed};

impl Ui<Warm> {
    /// Sets `node` active or inactive, marks it dirty as a backend
    /// would, and runs an update.
    fn set_active(&mut self, node: usize, active: bool) {
        self.world.set_active(node, active);
        self.mounted.mark_dirty(node);
        self.update(Duration::ZERO, false);
    }

    fn size(&self, node: usize) -> f32 {
        self.world.node(node).size
    }
}

/// A root node with `children`, its rules depending on [`Active`].
fn active_root(
    rules: impl FnOnce(&mut Cx<'_, Fake, Warm>) + 'static,
    children: impl FnOnce(&mut Cx<'_, Fake, Warm>) + 'static,
) -> impl View<Fake, Warm> {
    AnyView::new(|cx: &mut Cx<'_, Fake, Warm>| {
        let root = cx.spawn();
        cx.under(root, children);
        root
    })
    .when_in::<Active, _>(rules)
}

fn big(cx: &mut Cx<'_, Fake, Warm>) {
    cx.set::<Text>(|text, _| text.size(30.0));
}

#[test]
fn a_state_rule_on_an_element_overrides_its_call_site_while_active() {
    let mut ui = Ui::new(Warm);
    let node =
        ui.build(text("x").size(9.0).when_in::<Active, _>(big));
    assert_eq!(ui.size(node), 9.0);

    ui.set_active(node, true);
    assert_eq!(ui.size(node), 30.0);

    ui.set_active(node, false);
    assert_eq!(ui.size(node), 9.0);
}

#[test]
fn of_two_state_rules_on_one_element_the_later_overrides() {
    let mut ui = Ui::new(Warm);
    let node = ui.build(
        text("x").when_in::<Active, _>(big).when_in::<Active, _>(
            |cx: &mut Cx<'_, Fake, Warm>| {
                cx.set::<Text>(|text, _| text.size(40.0));
            },
        ),
    );

    ui.set_active(node, true);

    assert_eq!(ui.size(node), 40.0);
}

#[test]
fn of_two_state_rules_set_in_one_scope_the_later_overrides() {
    let mut ui = Ui::new(Warm);
    let node =
        ui.build(text("x").rules(|cx: &mut Cx<'_, Fake, Warm>| {
            cx.when::<Active>(|cx| {
                cx.set::<Text>(|text, _| text.size(30.0))
            });
            cx.when::<Active>(|cx| {
                cx.set::<Text>(|text, _| text.size(40.0))
            });
        }));

    ui.set_active(node, true);

    assert_eq!(ui.size(node), 40.0);
}

#[test]
fn a_state_rule_on_an_ancestor_fills_only_what_the_call_site_left_unset()
 {
    let mut ui = Ui::new(Warm);
    let root = ui.build(active_root(big, |cx| {
        cx.build(text("ruled"));
        cx.build(text("explicit").size(9.0));
    }));
    let [ruled, explicit] = ui.world.children(root)[..] else {
        panic!("two texts");
    };

    ui.set_active(root, true);

    assert_eq!(ui.size(ruled), 30.0, "read on the root, not its own");
    assert_eq!(ui.size(explicit), 9.0, "an explicit value opts out");
}

#[test]
fn a_state_rule_overrides_a_set_rule_set_inside_it() {
    let mut ui = Ui::new(Warm);
    let root = ui.build(active_root(big, |cx| {
        cx.set::<Text>(|text, _| text.size(20.0));
        cx.build(text("x"));
    }));
    let child = ui.world.children(root)[0];
    assert_eq!(ui.size(child), 20.0);

    ui.set_active(root, true);

    assert_eq!(ui.size(child), 30.0);
}

#[test]
fn the_node_a_state_rule_is_read_on_is_watched() {
    let mut ui = Ui::new(Warm);
    let root = ui.build(active_root(big, |cx| {
        cx.build(text("a"));
        cx.build(text("b"));
    }));

    assert_eq!(ui.world.watched, [root]);
}

#[test]
fn a_rebuilt_element_keeps_the_state_rule_around_it() {
    let mut ui = Ui::new(Warm);
    let root = ui.build(active_root(big, |cx| {
        cx.build(keyed(watch(|world: &World| world.key), |&pick| {
            text(pick.to_string()).boxed()
        }));
    }));
    let container = ui.world.children(root)[0];

    ui.world.key = 1;
    ui.world.version += 1;
    ui.update(Duration::ZERO, false);
    ui.set_active(root, true);

    let child = ui.world.children(container)[0];
    assert_eq!(ui.world.node(child).text, "1");
    assert_eq!(ui.size(child), 30.0);
}

#[test]
fn a_root_rule_applies_to_the_root_only() {
    let mut ui = Ui::new(Warm);
    let lone = ui.build(
        text("lone")
            .rules(|cx: &mut Cx<'_, Fake, Warm>| cx.root(big)),
    );
    let root = ui.build(
        AnyView::new(|cx: &mut Cx<'_, Fake, Warm>| {
            let root = cx.build(text("root"));
            cx.under(root, |cx| cx.build(text("child")));
            root
        })
        .rules(|cx: &mut Cx<'_, Fake, Warm>| cx.root(big)),
    );
    let child = ui.world.children(root)[0];

    assert_eq!(ui.size(lone), 30.0);
    assert_eq!(ui.size(root), 30.0);
    assert_eq!(ui.size(child), 14.0);
}

#[test]
fn an_outer_rule_overrides_a_default() {
    let mut ui = Ui::new(Warm);
    let nodes = ui.under(|cx| {
        cx.set::<Text>(|text, _| text.size(20.0));
        cx.scope(|cx| {
            cx.defaults(big);
            cx.build(text("x"));
        });
        cx.scope(|cx| {
            cx.defaults(|cx| {
                cx.set::<Text>(|mut text, _| {
                    text.text = "d".into();
                    text
                });
            });
            cx.build(text(Prop::Unset));
        });
    });

    assert_eq!(ui.size(nodes[0]), 20.0);
    assert_eq!(ui.world.node(nodes[1]).text, "d", "and still fills");
}

#[test]
fn a_state_rule_animates_over_a_transition_around_it() {
    let mut ui = Ui::new(Warm);
    let node = ui.build(
        text("x")
            .size(10.0)
            .when_in::<Active, _>(big)
            .transition(Warm::curve),
    );

    ui.set_active(node, true);
    ui.update(Duration::from_millis(500), false);

    assert_eq!(ui.size(node), 20.0);
}

#[test]
fn a_bound_prop_in_a_state_rule_is_tracked() {
    let mut ui = Ui::new(Warm);
    let node = ui.build(text("x").when_in::<Active, _>(
        |cx: &mut Cx<'_, Fake, Warm>| {
            cx.set::<Text>(|text, _| {
                text.size(watch(|world: &World| world.count as f32))
            });
        },
    ));
    ui.set_active(node, true);

    ui.world.set(40);
    ui.update(Duration::ZERO, false);

    assert_eq!(ui.size(node), 40.0);
}

/// A bare node whose size follows `value` through an effect.
fn sized(value: Prop<World, f32>) -> AnyView<Fake, Warm> {
    AnyView::new(move |cx: &mut Cx<'_, Fake, Warm>| {
        let node = cx.spawn();
        cx.effect(node, value, |world, node, size| {
            world.writes += 1;
            world.nodes[node].as_mut().expect("a live node").size =
                *size;
        });
        node
    })
}

#[test]
fn an_effect_runs_at_build_and_when_its_value_changes() {
    let mut ui = Ui::new(Warm);
    let node = ui.build(sized(
        watch(|world: &World| world.count as f32).into(),
    ));
    assert_eq!(ui.size(node), 0.0);
    assert_eq!(ui.world.writes, 1, "once, at build");

    ui.world.set(7);
    ui.update(Duration::ZERO, false);
    assert_eq!(ui.size(node), 7.0);

    ui.world.set(7);
    ui.update(Duration::ZERO, false);
    assert_eq!(ui.world.writes, 2, "not for an equal value");
}

#[test]
fn an_effect_ends_with_its_node() {
    let mut ui = Ui::new(Warm);
    let node = ui.build(sized(
        watch(|world: &World| world.count as f32).into(),
    ));
    assert_eq!(ui.mounted.effects_len(), 1);

    <Fake as crate::Backend>::despawn(&mut ui.world, node);
    ui.update(Duration::ZERO, false);

    assert_eq!(ui.mounted.effects_len(), 0);
}
