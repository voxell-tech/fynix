//! A view written against `Interactive`, on a backend without Bevy.

use core::any::TypeId;

use fynix::{Backend, Condition, Cx, Mounted, ScopedExt, View};
use fynix_interact::{
    Action, Hovered, InteractExt, Interactive, Role, Semantics,
};

#[derive(Default)]
struct World {
    nodes: Vec<Node>,
    pressed: u32,
}

#[derive(Default)]
struct Node {
    actions: Vec<Action<Fake>>,
    said: Semantics,
}

struct Fake;
struct Never;

impl Backend for Fake {
    type World = World;
    type Node = usize;

    fn spawn(
        world: &mut World,
        _: Option<usize>,
        _: Option<TypeId>,
    ) -> usize {
        world.nodes.push(Node::default());
        world.nodes.len() - 1
    }

    fn despawn(_: &mut World, _: usize) {}

    fn reorder(_: &mut World, _: usize, _: &[usize]) {}
}

impl Condition<Fake> for Never {
    fn holds(_: &World, _: usize) -> bool {
        false
    }

    fn watch(_: &mut World, _: usize) {}
}

impl Interactive for Fake {
    type Hovered = Never;
    type Pressed = Never;
    type Focused = Never;

    fn on_activate(
        world: &mut World,
        node: usize,
        run: Action<Fake>,
    ) {
        world.nodes[node].actions.push(run);
    }

    fn describe(
        world: &mut World,
        node: usize,
        semantics: Semantics,
    ) {
        let said = &mut world.nodes[node].said;
        if semantics.role.is_some() {
            said.role = semantics.role;
        }
        if semantics.label.is_some() {
            said.label = semantics.label;
        }
    }
}

struct Plain;

impl<T> View<Fake, T> for Plain {
    fn build(self, cx: &mut Cx<'_, Fake, T>) -> usize {
        Fake::spawn(cx.world, None, None)
    }
}

fn pressable<B: Interactive, T: 'static>(
    view: impl View<B, T>,
    action: impl Fn(&mut B::World) + Send + Sync + 'static,
) -> impl View<B, T> {
    view.when_in::<Hovered, _>(|_: &mut Cx<'_, B, T>| {})
        .described(Role::Slider, "Save")
        .accessible(Role::Button)
        .on_activate(action)
}

#[test]
fn a_view_is_activated_and_described_without_bevy() {
    let mut world = World::default();
    let mut mounted = Mounted::<Fake, ()>::default();
    let mut cx = Cx::new(&mut world, &(), &mut mounted);
    let node = cx.build(pressable(Plain, |world: &mut World| {
        world.pressed += 1;
    }));
    drop(cx);
    let said = world.nodes[node].said.clone();
    assert_eq!(said.role, Some(Role::Button));
    assert_eq!(said.label.as_deref(), Some("Save"));
    let run = world.nodes[node].actions.remove(0);
    run(&mut world);
    assert_eq!(world.pressed, 1);
}
