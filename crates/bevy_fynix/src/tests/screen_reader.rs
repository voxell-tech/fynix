//! The interface as a platform's screen reader reads and uses it,
//! through `accesskit_consumer` as the adapters do.

use core::time::Duration;

use accesskit::{Live, Node, NodeId, Role, Tree, TreeId, TreeUpdate};
use accesskit_consumer::{
    FilterResult, Node as Read, Tree as Reader, TreeChangeHandler,
    common_filter,
};
use bevy::a11y::{
    AccessibilityNode, AccessibilityRequested, ActionRequest,
};
use bevy::app::App;
use bevy::asset::Handle;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::{ChildOf, Children};
use bevy::ecs::query::With;
use bevy::ecs::resource::Resource;
use bevy::ecs::world::World;
use bevy::image::Image;
use bevy::input_focus::InputFocus;
use bevy::math::Rect;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::{ScrollPosition, px};
use bevy::ui_widgets::{ButtonPlugin, CheckboxPlugin, MenuPlugin};
use lenz::Lenz;

use super::layout::laid_out;
use super::{Plain, children};
use crate::accessibility::{
    Accessible, AccessibleExt, Action, ActionData, find, on_action,
    perform, read,
};
use crate::dock::{
    DockAreaStyle, DockLeaf, DockPlugin, DockRegistry, DockTree,
    DockWindowKind, dock,
};
use crate::interact::InteractExt;
use crate::views::{
    Axis, ContextMenuExt, FrameProps, MenuEntry, RowSlot, Span,
    TooltipExt, button, checkbox, column, divider, dropdown,
    field_row, foldable, icon, label, menu_button, menu_item,
    number_field, overlay, popup, rich, rich_field, row, scroll,
    segmented, slider, submenu, text_field, tinted_icon,
    virtual_list,
};
use crate::{
    AnyView, Bevy, View, ViewExt, bind_resource, mount, resource,
};

const WINDOW: NodeId = NodeId(u64::MAX);

#[derive(Resource, Lenz, Default)]
struct Torch {
    name: String,
    is_lit: bool,
    range: f32,
    height: f64,
    wood: usize,
}

/// An app with a screen reader on.
fn app() -> App {
    let mut app = laid_out();
    app.add_plugins((ButtonPlugin, CheckboxPlugin, MenuPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            Duration::from_millis(50),
        ))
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

/// The role of each node a screen reader finds as it goes through the
/// window, and its name or what else it says.
fn read_by(reader: &Reader) -> Vec<(Role, Option<String>)> {
    fn visit(node: Read, found: &mut Vec<(Role, Option<String>)>) {
        let said = node.label().or_else(|| node.value());
        found.push((node.role(), said));
        for child in node.filtered_children(common_filter) {
            visit(child, found);
        }
    }
    let mut found = Vec::new();
    visit(reader.state().root(), &mut found);
    found
}

/// How many frames it takes until every change is published.
const SETTLED: usize = 8;

/// Runs the app until everything is published, and reads it.
fn read_settled(app: &mut App) -> Vec<(Role, Option<String>)> {
    for _ in 0..SETTLED {
        app.update();
    }
    read_by(&Reader::new(tree_of(app.world_mut()), true))
}

fn mounted(view: impl View<Bevy, Plain>) -> (App, Entity) {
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

#[test]
fn a_node_is_published_without_what_it_stops_answering() {
    let (mut app, _) = mounted(scroll((label("a"),)));
    read_settled(&mut app);
    let area = read(app.world_mut())[0].node;
    on_action(
        app.world_mut(),
        area,
        Action::ScrollUp,
        Box::new(|_, _, _| Ok(())),
    );
    app.world_mut().entity_mut(area).remove::<ScrollPosition>();
    read_settled(&mut app);
    let described = app.world().get::<AccessibilityNode>(area);
    let described = described.unwrap();
    assert!(!described.supports_action(Action::ScrollDown));
    // A handler answers it.
    assert!(described.supports_action(Action::ScrollUp));
}

#[test]
fn a_request_of_a_screen_reader_runs() {
    let (mut app, _) = mounted(column((
        text_field(bind_resource(Torch::cursor().name()))
            .named("Name".to_string()),
        button(label("Burn")).on_activate(|world| {
            world.resource_mut::<Torch>().name.push_str(" burnt");
        }),
    )));
    read_settled(&mut app);
    let mut request = |name: &str, action, data| {
        let node = find(app.world_mut(), name).unwrap().node;
        app.world_mut().write_message(ActionRequest(
            accesskit::ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: NodeId(node.to_bits()),
                data,
            },
        ));
        app.update();
        app.world().resource::<Torch>().name.clone()
    };
    let oak = Some(ActionData::Value("Oak".into()));
    assert_eq!(request("Name", Action::SetValue, oak), "Oak");
    assert_eq!(request("Burn", Action::Click, None), "Oak burnt");
}

#[test]
fn a_text_or_a_frame_with_a_description_is_read() {
    let (mut app, _) = mounted(column((
        label("12:03").describing(|clock| clock.set_live(Live::Off)),
        row((label("Oak"), label("Pine"))).named("Wood".to_string()),
    )));
    let read = read_settled(&mut app);
    assert!(read.contains(&named(Role::Label, "12:03")), "{read:?}");
    assert!(read.contains(&named(Role::Group, "Wood")), "{read:?}");
}

/// Every exported view, each showing something of the [`Torch`].
fn gallery() -> Vec<(&'static str, AnyView<Bevy, Plain>)> {
    let name = || bind_resource(Torch::cursor().name());
    let is_lit = || bind_resource(Torch::cursor().is_lit());
    let wood = || bind_resource(Torch::cursor().wood());
    let height = || bind_resource(Torch::cursor().height());
    let shown = || resource::<Torch, _>(|torch| torch.name.clone());
    let icon_of = Handle::<Image>::default;
    let burn = |world: &mut World| {
        world.resource_mut::<Torch>().name.push_str(" burnt");
    };
    vec![
        ("label", label(shown()).boxed()),
        (
            "rich",
            rich(resource::<Torch, _>(|torch| {
                vec![Span::new(torch.name.clone()), Span::new("!")]
            }))
            .boxed(),
        ),
        ("icon", icon(icon_of()).named("Flame".to_string()).boxed()),
        (
            "tinted_icon",
            tinted_icon(icon_of()).on_activate(burn).boxed(),
        ),
        ("button", button(label(shown())).on_activate(burn).boxed()),
        ("checkbox", checkbox(is_lit()).boxed()),
        ("divider", divider(Axis::Horizontal).boxed()),
        (
            "text_field",
            text_field(name()).placeholder("Name").boxed(),
        ),
        ("number_field", number_field(height()).unit("m").boxed()),
        (
            "slider",
            slider(bind_resource(Torch::cursor().range())).boxed(),
        ),
        ("segmented", segmented(["Oak", "Pine"], wood()).boxed()),
        (
            "dropdown",
            dropdown(["Oak", "Pine"], wood(), icon_of()).boxed(),
        ),
        (
            "menu_button",
            menu_button(
                "File",
                [
                    MenuEntry::section("Files"),
                    MenuEntry::Checked("Lit".into(), true),
                    MenuEntry::Noted("New".into(), "Ctrl+N".into()),
                ],
                move |world, _| burn(world),
            )
            .boxed(),
        ),
        (
            "context_menu",
            row((label(shown()),))
                .context_menu(move || {
                    (
                        menu_item(label("Burn")).on_activate(burn),
                        submenu(label("More"), || {
                            (menu_item(label("Move")),)
                        }),
                    )
                })
                .boxed(),
        ),
        (
            "tooltip",
            button(icon(icon_of()))
                .tooltip(|| label("Lights it"))
                .on_activate(burn)
                .boxed(),
        ),
        ("popup", popup(Rect::default(), (label(shown()),)).boxed()),
        (
            "field_row",
            field_row(label(shown()), text_field(name())).boxed(),
        ),
        (
            "foldable",
            foldable(label(shown()), checkbox(is_lit())).boxed(),
        ),
        (
            "scroll",
            scroll((label(shown()), overlay((label("over"),))))
                .height(px(10.0))
                .named("Woods".to_string())
                .boxed(),
        ),
        (
            "virtual_list",
            column((virtual_list(
                resource::<Torch, _>(|torch| 8 * torch.wood),
                20.0,
                |slot: RowSlot| {
                    let row = slot.index().map(|at| at.to_string());
                    button(label(row)).on_activate(|_| {}).boxed()
                },
            ),))
            .height(px(100.0))
            .boxed(),
        ),
        ("rich_field", rich_field().placeholder("Note").boxed()),
        ("dock", dock::<Plain>()),
    ]
}

/// Adds a dock of two windows, for the view of the gallery.
fn add_dock(app: &mut App) {
    let window = |name: &str| {
        DockWindowKind::new(name, || {
            checkbox(bind_resource(Torch::cursor().is_lit())).boxed()
        })
        .subtitle(|| label("open").boxed())
        .actions(|| {
            button(label("Clear")).on_activate(|_| {}).boxed()
        })
    };
    app.add_plugins(DockPlugin::<Plain>::default());
    app.world_mut()
        .resource_mut::<DockRegistry<Plain>>()
        .register("one", window("One"))
        .register("two", window("Two"));
    let mut tree = DockTree::new();
    let windows = vec!["one".into(), "two".into()];
    tree.set_root_leaf(
        DockLeaf::new("left", DockAreaStyle::TabBar)
            .with_windows(windows),
    );
    app.insert_resource(tree);
}

/// A screen reader that follows the changes of the interface, and
/// reads each node as it does so.
struct Follower;

impl Follower {
    fn read(node: &Read) {
        node.label();
        node.value();
        node.description();
        node.labelled_by().for_each(drop);
        node.controls().for_each(drop);
        node.active_descendant();
        node.is_selected();
        node.toggled();
    }
}

impl TreeChangeHandler for Follower {
    fn node_added(&mut self, node: &Read) {
        Self::read(node);
    }

    fn node_updated(&mut self, _: &Read, node: &Read) {
        Self::read(node);
    }

    fn focus_moved(&mut self, _: Option<&Read>, now: Option<&Read>) {
        now.into_iter().for_each(Self::read);
    }

    fn node_removed(&mut self, node: &Read) {
        Self::read(node);
    }
}

/// Every control in `tree`, with what is in it.
fn controls(tree: Vec<Accessible>) -> Vec<Accessible> {
    tree.into_iter()
        .flat_map(|mut part| {
            let children = core::mem::take(&mut part.children);
            let within = controls(children);
            part.is_control()
                .then_some(part)
                .into_iter()
                .chain(within)
        })
        .collect()
}

/// Asserts that `reader` has every control of the interface by its
/// name, with the actions it answers.
fn check(app: &mut App, reader: &Reader, view: &str) {
    for control in controls(read(app.world_mut())) {
        let id = NodeId(control.node.to_bits());
        let node = reader
            .state()
            .node_by_tree_local_id(id, TreeId::ROOT)
            .unwrap_or_else(|| panic!("{view}: no {control}"));
        let name = node
            .label()
            .or_else(|| node.placeholder().map(str::to_string))
            .unwrap_or_default();
        assert_eq!(name, control.name, "{view}: {control}");
        assert_eq!(node.role(), control.role, "{view}: {control}");
        assert_ne!(
            common_filter(&node),
            FilterResult::ExcludeNode,
            "{view}: {control}"
        );
        for &action in &control.actions {
            assert!(
                node.data().supports_action(action),
                "{view}: {control} answers {action:?}"
            );
        }
    }
}

/// Runs a frame, and has `reader` follow what changed in it.
fn follow(app: &mut App, reader: &mut Reader) {
    app.update();
    let tree = tree_of(app.world_mut());
    reader.update_and_process_changes(tree, &mut Follower);
}

/// [`follow`]s until every change is published, and [`check`]s it.
fn follow_settled(app: &mut App, reader: &mut Reader, view: &str) {
    (0..SETTLED).for_each(|_| follow(app, reader));
    check(app, reader, view);
}

#[test]
fn every_view_can_be_followed_while_it_changes() {
    for (view, build) in gallery() {
        let mut app = app();
        add_dock(&mut app);
        app.world_mut().resource_mut::<Torch>().wood = 1;
        let root = mount::<Plain>(app.world_mut(), build);
        let tree = tree_of(app.world_mut());
        let reader = &mut Reader::new(tree, true);
        follow_settled(&mut app, reader, view);

        *app.world_mut().resource_mut::<Torch>() = Torch {
            name: "Wall torch".into(),
            is_lit: true,
            wood: 0,
            range: 0.5,
            height: 2.0,
        };
        follow_settled(&mut app, reader, view);

        // Whatever opens is opened, and then what is in it is used.
        for _ in 0..2 {
            for control in controls(read(app.world_mut())) {
                for &action in &control.actions {
                    // Refused where it needs a value, or is gone.
                    let _ = perform(
                        app.world_mut(),
                        control.node,
                        action,
                        None,
                    );
                    follow(&mut app, reader);
                }
            }
            follow_settled(&mut app, reader, view);
        }

        if let Ok(root) = app.world_mut().get_entity_mut(root) {
            root.despawn();
        }
        follow_settled(&mut app, reader, view);
    }
}
