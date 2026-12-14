//! Views removed by `keyed` and `each` animating out, against the
//! fake backend.

use core::time::Duration;
use std::string::{String, ToString};
use std::vec::Vec;

use super::{Fake, Ui, Warm, World, text, watch};
use crate::{Cx, ViewExt, each, keyed};

/// Warm's curve, one second long.
const CURVE: Duration = Duration::from_secs(1);

impl World {
    fn replace_list(&mut self, list: &[u32]) {
        self.list = list.to_vec();
        self.version += 1;
    }
}

/// An `each` over `list` whose rows have a transition, and enter and
/// leave over Warm's curve when `present`, and its container.
fn rows(list: &[u32], present: bool) -> (Ui<Warm>, usize) {
    let mut ui = Ui::new(Warm);
    ui.world.replace_list(list);
    let [container] = ui.under(move |cx: &mut Cx<'_, Fake, Warm>| {
        cx.transition(Warm::curve);
        let rows = each(
            watch(|world: &World| world.list.clone()),
            |&id| id,
            |&id| text(id.to_string()).boxed(),
        );
        if present {
            cx.build(rows.presence(Warm::curve));
        } else {
            cx.build(rows);
        }
    })[..] else {
        panic!("a container");
    };
    (ui, container)
}

fn texts(ui: &Ui<Warm>, container: usize) -> Vec<String> {
    ui.world
        .children(container)
        .into_iter()
        .map(|node| ui.world.node(node).text.clone())
        .collect()
}

#[test]
fn a_removed_row_fades_then_collapses_then_despawns() {
    let (mut ui, container) = rows(&[1, 2], true);
    let two = ui.world.children(container)[1];

    ui.world.replace_list(&[1]);
    ui.update(Duration::ZERO, false);
    assert!(ui.world.node(two).leaving);
    assert_eq!(ui.world.node(two).collapsed, None, "fading first");

    ui.update(CURVE, false);
    assert_eq!(ui.world.node(two).collapsed, Some(0.0));

    ui.update(CURVE / 2, false);
    assert_eq!(ui.world.node(two).collapsed, Some(0.5));

    ui.update(CURVE / 2, false);
    assert!(!ui.world.is_alive(two));
    assert_eq!(texts(&ui, container), ["1"]);
}

#[test]
fn a_leaving_row_keeps_its_place_among_the_rest() {
    let (mut ui, container) = rows(&[1, 2, 3], true);

    ui.world.replace_list(&[1, 3]);
    ui.update(Duration::ZERO, false);
    assert_eq!(texts(&ui, container), ["1", "2", "3"]);

    ui.world.replace_list(&[3, 1, 4]);
    ui.update(Duration::ZERO, false);
    assert_eq!(
        texts(&ui, container),
        ["3", "1", "2", "4"],
        "still after the row it followed"
    );

    ui.update(CURVE * 2, false);
    ui.update(Duration::ZERO, false);
    ui.world.replace_list(&[4, 3, 1]);
    ui.update(Duration::ZERO, false);
    assert_eq!(
        texts(&ui, container),
        ["4", "3", "1"],
        "and gone after"
    );
}

#[test]
fn a_leaving_row_despawned_with_its_container_is_untracked() {
    let (mut ui, container) = rows(&[1, 2], true);
    let two = ui.world.children(container)[1];
    ui.world.replace_list(&[1]);
    ui.update(Duration::ZERO, false);

    <Fake as crate::Backend>::despawn(&mut ui.world, container);
    ui.update(Duration::ZERO, false);

    assert!(!ui.mounted.is_leaving(two));
}

/// A keyed view of the key as text, swapped over Warm's curve, and
/// its container.
fn picks() -> (Ui<Warm>, usize) {
    let mut ui = Ui::new(Warm);
    let [container] = ui.under(|cx: &mut Cx<'_, Fake, Warm>| {
        cx.transition(Warm::curve);
        cx.build(
            keyed(watch(|world: &World| world.key), |&pick| {
                text(pick.to_string()).boxed()
            })
            .presence(Warm::curve),
        );
    })[..] else {
        panic!("a container");
    };
    (ui, container)
}

fn set_pick(ui: &mut Ui<Warm>, pick: u32) {
    ui.world.key = pick;
    ui.world.version += 1;
}

#[test]
fn an_inserted_row_is_held_then_its_space_expands_then_it_is_released()
 {
    let (mut ui, container) = rows(&[1], true);

    ui.world.replace_list(&[1, 2]);
    ui.update(Duration::ZERO, false);
    let two = ui.world.children(container)[1];
    assert!(ui.world.node(two).held, "out of the layout, unmeasured");
    assert!(ui.mounted.is_entering(two));

    ui.update(Duration::ZERO, false);
    assert!(!ui.world.node(two).held);
    assert_eq!(ui.world.node(two).collapsed, Some(1.0), "no space");

    ui.update(CURVE / 2, false);
    assert_eq!(ui.world.node(two).collapsed, Some(0.5));
    assert!(!ui.world.node(two).released);

    ui.update(CURVE / 2, false);
    assert!(ui.world.node(two).released);
    assert_eq!(ui.world.node(two).collapsed, None);
    assert!(!ui.mounted.is_entering(two));
}

#[test]
fn rows_without_a_presence_enter_and_leave_immediately_regardless_of_their_transition()
 {
    let (mut ui, container) = rows(&[1, 2], false);
    let two = ui.world.children(container)[1];

    ui.world.replace_list(&[1, 3]);
    ui.update(Duration::ZERO, false);
    let three = ui.world.children(container)[1];

    assert!(!ui.world.is_alive(two));
    assert!(!ui.world.node(three).held);
    assert!(!ui.mounted.is_entering(three));
}

#[test]
fn a_swap_fades_out_collapses_then_expands_in() {
    let (mut ui, container) = picks();
    let old = ui.world.children(container)[0];

    set_pick(&mut ui, 1);
    ui.update(Duration::ZERO, false);
    let new = ui.world.children(container)[1];
    assert!(ui.world.node(old).leaving);
    assert!(ui.world.node(new).held);

    ui.update(CURVE / 2, false);
    assert_eq!(ui.world.node(old).collapsed, None, "fading");
    assert!(ui.world.node(new).held);

    ui.update(CURVE / 2, false);
    assert_eq!(ui.world.node(old).collapsed, Some(0.0));
    assert!(ui.world.node(new).held, "waiting for the collapse");

    ui.update(CURVE / 2, false);
    assert_eq!(ui.world.node(old).collapsed, Some(0.5));
    assert!(ui.world.node(new).held);

    ui.update(CURVE / 2, false);
    assert!(!ui.world.is_alive(old));
    assert_eq!(ui.world.node(new).collapsed, Some(1.0), "expanding");

    ui.update(CURVE, false);
    assert!(ui.world.node(new).released);
    assert_eq!(texts(&ui, container), ["1"]);
}

#[test]
fn a_row_added_while_another_leaves_waits_for_it() {
    let (mut ui, container) = rows(&[1, 2], true);
    let two = ui.world.children(container)[1];

    ui.world.replace_list(&[1, 3]);
    ui.update(Duration::ZERO, false);
    let three = ui.world.children(container)[2];
    ui.update(CURVE, false);
    ui.update(CURVE / 2, false);
    assert!(ui.world.is_alive(two));
    assert!(ui.world.node(three).held);

    ui.update(CURVE / 2, false);
    assert!(!ui.world.is_alive(two));
    assert_eq!(ui.world.node(three).collapsed, Some(1.0));
}

#[test]
fn reduced_motion_skips_every_phase_of_a_swap() {
    let (mut ui, container) = picks();
    let old = ui.world.children(container)[0];

    set_pick(&mut ui, 1);
    ui.update(Duration::ZERO, true);

    let new = ui.world.children(container)[0];
    assert!(!ui.world.is_alive(old));
    assert!(ui.world.node(new).released);
    assert!(!ui.world.node(new).held);
    assert!(!ui.mounted.is_entering(new));
    assert_eq!(texts(&ui, container), ["1"]);
}

#[test]
fn a_swap_again_while_held_despawns_the_unshown_view_immediately() {
    let (mut ui, container) = picks();
    set_pick(&mut ui, 1);
    ui.update(Duration::ZERO, false);
    let one = ui.world.children(container)[1];

    set_pick(&mut ui, 2);
    ui.update(Duration::ZERO, false);

    assert!(!ui.world.is_alive(one), "never shown, so not faded");
    assert!(!ui.mounted.is_entering(one));
}

#[test]
fn a_swap_again_while_expanding_collapses_what_had_grown() {
    let (mut ui, container) = picks();
    set_pick(&mut ui, 1);
    ui.update(Duration::ZERO, false);
    ui.update(CURVE, false);
    ui.update(CURVE, false);
    ui.update(CURVE / 4, false);
    let one = ui.world.children(container)[0];
    assert_eq!(ui.world.node(one).collapsed, Some(0.75));

    set_pick(&mut ui, 2);
    ui.update(Duration::ZERO, false);

    assert!(ui.world.node(one).leaving);
    assert!(!ui.mounted.is_entering(one));
    ui.update(CURVE / 2, false);
    assert_eq!(
        ui.world.node(one).collapsed,
        Some(0.875),
        "from where it was, to nothing"
    );
}
