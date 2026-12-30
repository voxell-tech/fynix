//! The interface as a platform's screen reader reads and uses it,
//! through `accesskit_consumer` as the adapters do.

use accesskit::{Node, NodeId, Role, Tree, TreeId, TreeUpdate};
use accesskit_consumer::{Node as Read, Tree as Reader};
use bevy::a11y::{AccessibilityNode, AccessibilityRequested};
use bevy::app::App;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::query::With;
use bevy::ecs::resource::Resource;
use bevy::ecs::world::World;
use bevy::input_focus::InputFocus;
use bevy::ui_widgets::{ButtonPlugin, CheckboxPlugin, MenuPlugin};
use lenz::Lenz;

use super::layout::laid_out;
use super::{Plain, children};
use crate::views::{field_row, foldable, label, text_field};
use crate::{View, bind_resource, mount};

const WINDOW: NodeId = NodeId(u64::MAX);

#[derive(Resource, Lenz, Default)]
struct Torch {
    name: String,
}

/// An app with a screen reader on.
fn app() -> App {
    let mut app = laid_out();
    app.add_plugins((ButtonPlugin, CheckboxPlugin, MenuPlugin))
        .init_resource::<Torch>();
    app.world().resource::<AccessibilityRequested>().set(true);
    app
}

/// Every described node and the focus, as `bevy_winit` collects them.
fn tree_of(world: &mut World) -> TreeUpdate {
    let described = world
        .query_filtered::<Entity, With<AccessibilityNode>>()
        .iter(world)
        .collect::<Vec<_>>();
    let id = |entity: Entity| NodeId(entity.to_bits());
    let mut window = Node::new(Role::Window);
    let mut nodes = Vec::new();
    for &entity in &described {
        let mut node =
            world.get::<AccessibilityNode>(entity).unwrap().0.clone();
        for &child in
            world.get::<Children>(entity).into_iter().flatten()
        {
            if described.contains(&child) {
                node.push_child(id(child));
            }
        }
        if world
            .get::<ChildOf>(entity)
            .is_none_or(|up| !described.contains(&up.parent()))
        {
            window.push_child(id(entity));
        }
        nodes.push((id(entity), node));
    }
    nodes.push((WINDOW, window));
    let focus = world
        .get_resource::<InputFocus>()
        .and_then(InputFocus::get)
        .filter(|focused| described.contains(focused));
    TreeUpdate {
        nodes,
        tree: Some(Tree::new(WINDOW)),
        tree_id: TreeId::ROOT,
        focus: focus.map_or(WINDOW, id),
    }
}

/// The role and the name of each node a screen reader finds as it
/// goes through the window.
fn read_by(reader: &Reader) -> Vec<(Role, Option<String>)> {
    fn visit(node: Read, found: &mut Vec<(Role, Option<String>)>) {
        found.push((node.role(), node.label()));
        for child in node.children() {
            visit(child, found);
        }
    }
    let mut found = Vec::new();
    visit(reader.state().root(), &mut found);
    found
}

/// Runs the app until everything is published, and reads it.
fn read_settled(app: &mut App) -> Vec<(Role, Option<String>)> {
    for _ in 0..30 {
        app.update();
    }
    read_by(&Reader::new(tree_of(app.world_mut()), true))
}

fn mounted(view: impl View<crate::Bevy, Plain>) -> (App, Entity) {
    let mut app = app();
    let root = mount::<Plain>(app.world_mut(), view);
    // Before anything is published.
    read_by(&Reader::new(tree_of(app.world_mut()), true));
    (app, root)
}

fn named(role: Role, name: &str) -> (Role, Option<String>) {
    (role, Some(name.into()))
}

#[test]
fn a_control_is_called_what_its_label_says() {
    let (mut app, _) = mounted(field_row(
        label("Name"),
        text_field(bind_resource(Torch::cursor().name())),
    ));
    let read = read_settled(&mut app);
    assert!(read.contains(&named(Role::TextInput, "Name")));
}

#[test]
fn a_control_outlives_its_label() {
    let (mut app, root) =
        mounted(foldable(label("Place"), label("body")));
    let fold = named(Role::DisclosureTriangle, "Place");
    assert!(read_settled(&mut app).contains(&fold));

    let row = children(&app, root)[0];
    let header = children(&app, row)[1];
    app.world_mut().entity_mut(header).despawn();
    app.update();
    read_by(&Reader::new(tree_of(app.world_mut()), true));
    let read = read_settled(&mut app);
    assert!(read.contains(&(Role::DisclosureTriangle, None)));
}
