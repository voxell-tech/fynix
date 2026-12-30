//! The interface as whoever does not look at it reads and uses it.

use bevy::a11y::{AccessibilityNode, AccessibilityRequested};
use bevy::app::App;
use bevy::asset::Handle;
use bevy::camera::{Camera, Camera2d, RenderTarget, Viewport};
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::query::With;
use bevy::ecs::resource::Resource;
use bevy::ecs::world::World;
use bevy::math::{Rect, UVec2, Vec2};
use bevy::ui::{
    ComputedNode, UiGlobalTransform, UiRect, UiScale, UiTargetCamera,
    px,
};
use bevy::ui_widgets::{ButtonPlugin, CheckboxPlugin, MenuPlugin};
use bevy::window::{PrimaryWindow, Window, WindowRef};
use lenz::Lenz;

use super::Plain;
use super::layout::{laid_out, laid_out_at};
use crate::accessibility::{
    AccessibleExt, Action, ActionData, NotFound, Refused, Role,
    accesskit, changes, find, find_for, find_group_in, find_in,
    outline, perform, read,
};
use crate::interact::InteractExt;
use crate::views::{
    ContextMenuExt, FrameProps, button, checkbox, column, dropdown,
    field_row, foldable, frame, label, menu_button, menu_item,
    number_field, open_context_menu, popup, row, scroll, segmented,
    slider, text_field,
};
use crate::{View, ViewExt, bind_resource, mount, resource};

#[derive(Resource, Lenz, Default)]
struct Torch {
    name: String,
    is_lit: bool,
    range: f32,
    height: f64,
    wood: usize,
    mode: usize,
    burnt: u32,
}

fn app() -> App {
    let mut app = laid_out();
    app.add_plugins((ButtonPlugin, CheckboxPlugin, MenuPlugin))
        .insert_resource(Torch {
            name: "Wall torch".into(),
            range: 0.5,
            height: 1.5,
            wood: 1,
            ..Torch::default()
        });
    app
}

fn form() -> impl View<crate::Bevy, Plain> {
    column((
        label(resource::<Torch, _>(|torch| {
            format!("Burnt {}", torch.burnt)
        })),
        row((
            field_row(
                label("Name"),
                text_field(bind_resource(Torch::cursor().name())),
            ),
            field_row(
                label("Lit"),
                checkbox(bind_resource(Torch::cursor().is_lit())),
            ),
            slider(bind_resource(Torch::cursor().range()))
                .named("Range".to_string()),
        )),
        foldable(
            label("Place"),
            field_row(
                label("Position"),
                row((
                    number_field(bind_resource(
                        Torch::cursor().height(),
                    ))
                    .range(0.0, 10.0)
                    .named("x".to_string()),
                    number_field(bind_resource(
                        Torch::cursor().height(),
                    ))
                    .named("y".to_string()),
                )),
            ),
        ),
        dropdown(
            ["Oak", "Pine", "Birch"],
            bind_resource(Torch::cursor().wood()),
            Handle::default(),
        )
        .named("Wood".to_string()),
        segmented(
            ["Move", "Turn"],
            bind_resource(Torch::cursor().mode()),
        ),
        button(label("Burn")).on_activate(|world| {
            world.resource_mut::<Torch>().burnt += 1;
        }),
    ))
}

/// The outline of what is shown, without the refs.
fn shown(app: &mut App) -> String {
    let text = outline(&read(app.world_mut()));
    text.lines()
        .map(|line| match line.split_once(" [ref=") {
            Some((start, rest)) => {
                let end = rest.split_once(']').expect("a ref").1;
                format!("{start}{end}\n")
            }
            None => format!("{line}\n"),
        })
        .collect()
}

fn act(
    app: &mut App,
    control: &str,
    action: Action,
    data: Option<ActionData>,
) -> Result<(), String> {
    let found = find(app.world_mut(), control)
        .map_err(|why| why.to_string())?;
    perform(app.world_mut(), found.node, action, data)
        .map_err(|why| why.to_string())?;
    app.update();
    app.update();
    Ok(())
}

fn text(value: &str) -> Option<ActionData> {
    Some(ActionData::Value(value.into()))
}

#[test]
fn an_interface_is_read_as_what_it_is_called_and_set_to() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    app.update();
    assert_eq!(
        shown(&mut app),
        "\
- text: Burnt 0
- textbox \"Name\": Wall torch
- checkbox \"Lit\"
- slider \"Range\": 0.5
- disclosure \"Place\" [expanded]
- group \"Position\":
  - spinbutton \"x\": 1.5
  - spinbutton \"y\": 1.5
- combobox \"Wood\" [collapsed]: Pine
- radiogroup:
  - radio \"Move\" [checked]
  - radio \"Turn\"
- button \"Burn\"
"
    );
}

#[test]
fn a_control_is_used_by_what_it_is_called() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    app.update();
    let app = &mut app;

    act(app, "Name", Action::SetValue, text("Brazier")).unwrap();
    act(app, "Lit", Action::Click, None).unwrap();
    act(app, "Range", Action::SetValue, text("0.25")).unwrap();
    act(app, "Range", Action::Increment, None).unwrap();
    act(app, "Position > x", Action::SetValue, text("4")).unwrap();
    act(app, "Wood", Action::SetValue, text("birch")).unwrap();
    act(app, "radio \"Turn\"", Action::Click, None).unwrap();
    act(app, "burn", Action::Click, None).unwrap();

    let torch = app.world().resource::<Torch>();
    assert_eq!(torch.name, "Brazier");
    assert!(torch.is_lit);
    assert!((torch.range - 0.3).abs() < 1e-6);
    assert_eq!(torch.height, 4.0);
    assert_eq!((torch.wood, torch.mode, torch.burnt), (2, 1, 1));

    let before = shown(app);
    act(app, "Place", Action::Collapse, None).unwrap();
    assert_eq!(
        changes(&before, &shown(app)),
        "\
- disclosure \"Place\" [expanded]
- group \"Position\":
- spinbutton \"x\": 4
- spinbutton \"y\": 4
+ disclosure \"Place\" [collapsed]
"
    );
}

#[test]
fn what_a_press_switches_is_set_to_what_it_is_to_be() {
    let mut app = app();
    let shutter = button(label("Shutter"))
        .on_activate(|world| {
            let mut torch = world.resource_mut::<Torch>();
            torch.is_lit = !torch.is_lit;
            torch.burnt += 1;
        })
        .describing_as(
            resource::<Torch, _>(|torch| torch.is_lit),
            |described, &is_open| described.set_expanded(is_open),
        );
    let options = segmented(
        ["Move", "Turn"],
        bind_resource(Torch::cursor().mode()),
    );
    mount::<Plain>(
        app.world_mut(),
        column((
            shutter,
            checkbox(bind_resource(Torch::cursor().is_lit()))
                .named("Lit".to_string()),
            row((options,)).named("Mode".to_string()),
        )),
    );
    app.update();
    let app = &mut app;

    act(app, "Lit", Action::SetValue, text("true")).unwrap();
    act(app, "Lit", Action::SetValue, text("on")).unwrap();
    assert!(app.world().resource::<Torch>().is_lit);
    act(app, "Shutter", Action::Expand, None).unwrap();
    assert_eq!(app.world().resource::<Torch>().burnt, 0, "it is");
    act(app, "Shutter", Action::Collapse, None).unwrap();
    assert!(!app.world().resource::<Torch>().is_lit);

    act(app, "Mode", Action::SetValue, text("turn")).unwrap();
    assert_eq!(app.world().resource::<Torch>().mode, 1);
    let why = act(app, "Turn", Action::SetValue, text("false"));
    let why = why.unwrap_err();
    assert!(why.ends_with("choose another of its group instead"));
}

#[test]
fn a_number_is_read_and_set_with_its_unit() {
    let mut app = app();
    mount::<Plain>(
        app.world_mut(),
        number_field(bind_resource(Torch::cursor().height()))
            .unit("m")
            .named("Height".to_string()),
    );
    app.update();
    let app = &mut app;
    assert_eq!(shown(app), "- spinbutton \"Height\": 1.5 m\n");
    act(app, "Height", Action::SetValue, text("4 m")).unwrap();
    act(app, "Height", Action::Increment, None).unwrap();
    assert_eq!(shown(app), "- spinbutton \"Height\": 4.01 m\n");
}

#[test]
fn a_control_without_words_is_called_what_its_tooltip_says() {
    let mut app = app();
    let tip = |described: &mut accesskit::Node| {
        described.set_description("Restore the example values");
    };
    let hidden = |described: &mut accesskit::Node| {
        described.set_hidden();
    };
    mount::<Plain>(
        app.world_mut(),
        column((
            button(frame()).on_activate(|_| {}).describing(tip),
            button(label("Reset"))
                .on_activate(|_| {})
                .describing(tip),
            row((label("Not said"),)).describing(hidden),
            text_field(bind_resource(Torch::cursor().name()))
                .placeholder("A name"),
            field_row(
                label("Title").describing(|described| {
                    described.set_description("Shown above it");
                }),
                text_field(bind_resource(Torch::cursor().name()))
                    .placeholder("Type here"),
            ),
        )),
    );
    app.update();
    assert_eq!(
        shown(&mut app),
        "\
- button \"Restore the example values\"
- button \"Reset\" [description=\"Restore the example values\"]
- textbox \"A name\": Wall torch
- textbox \"Title\" [description=\"Shown above it\"]: Wall torch
"
    );
}

#[test]
fn what_cannot_be_done_says_what_can() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    app.update();
    let app = &mut app;

    let refused = |app: &mut App, control: &str, action, data| {
        let why = act(app, control, action, data).unwrap_err();
        why.split_once(" [ref=").map_or(
            why.clone(),
            |(start, rest)| {
                let end = rest.split_once(']').unwrap().1;
                format!("{start}{end}")
            },
        )
    };
    assert_eq!(
        refused(app, "Wood", Action::SetValue, text("Elm")),
        "combobox \"Wood\" [collapsed]: \"Elm\" is not one of its \
         options, which are [\"Oak\", \"Pine\", \"Birch\"]"
    );
    assert_eq!(
        refused(app, "Position > x", Action::SetValue, text("11")),
        "spinbutton \"x\": 11 is not from 0 to 10"
    );
    assert_eq!(
        refused(app, "Burn", Action::SetValue, text("1")),
        "button \"Burn\" does not answer SetValue, but Click"
    );
    assert!(
        refused(app, "Bur", Action::Click, None)
            .starts_with("nothing is called \"Bur\". There is ")
    );
}

#[test]
fn of_controls_called_the_same_it_says_where_each_is() {
    let mut app = app();
    let card = |name: &str| {
        row((label("a"), button(label("Remove"))))
            .accessible(crate::interact::Role::Group)
            .named(name.to_string())
    };
    mount::<Plain>(
        app.world_mut(),
        column((card("Torch"), card("Crate"))),
    );
    app.update();

    let why = find(app.world_mut(), "Remove").unwrap_err();
    let why = why.to_string();
    assert!(why.starts_with("2 are called \"Remove\""), "{why}");
    assert!(why.contains("in \"Torch\", button"), "{why}");
    let of_crate = find(app.world_mut(), "Crate > Remove").unwrap();
    let by_ref =
        find(app.world_mut(), of_crate.node.to_string().as_str());
    assert_eq!(by_ref.unwrap().node, of_crate.node);
}

#[test]
fn a_name_is_found_as_an_outline_writes_it() {
    let mut app = app();
    let names = ["A > B", "Say \"hi\"", "First\nSecond", "C:\\new"];
    let rows = names.map(|name| {
        button(frame())
            .on_activate(|_| {})
            .named(name.to_string())
            .boxed()
    });
    mount::<Plain>(
        app.world_mut(),
        column(rows.into_iter().collect::<Vec<_>>()),
    );
    app.update();
    let outlined = shown(&mut app);
    let lines = outlined.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), names.len(), "{outlined}");
    for (line, name) in lines.into_iter().zip(names) {
        let line = line.trim_start_matches("- ");
        let found = find(app.world_mut(), line).unwrap();
        assert_eq!(found.name, name);
    }
}

#[test]
fn a_control_called_as_a_ref_is_written_is_found() {
    let mut app = app();
    mount::<Plain>(
        app.world_mut(),
        row((
            button(label("4v4")).on_activate(|_| {}),
            button(label("Burn")).on_activate(|_| {}),
        )),
    );
    app.update();
    let named = |app: &mut App, name: &str| {
        find(app.world_mut(), name).map(|found| found.name)
    };
    for name in ["4v4", "\"4v4\"", "button \"4v4\""] {
        assert_eq!(named(&mut app, name), Ok("4v4".into()), "{name}");
    }
    let none = named(&mut app, "ref=4v4");
    assert!(matches!(none, Err(NotFound::Gone(_))));
    let none = named(&mut app, "5v5");
    assert!(matches!(none, Err(NotFound::Gone(_))));

    // The ref wins over a name written the same.
    let burn = find(app.world_mut(), "Burn").unwrap().node;
    mount::<Plain>(
        app.world_mut(),
        button(label(burn.to_string())).on_activate(|_| {}),
    );
    app.update();
    let written = burn.to_string();
    assert_eq!(named(&mut app, &written), Ok("Burn".into()));
    let quoted = format!("{written:?}");
    assert_eq!(named(&mut app, &quoted), Ok(written));
}

#[test]
fn a_control_in_two_groups_called_the_same_is_one() {
    let mut app = app();
    let inner = row((button(label("B")), button(label("C"))));
    mount::<Plain>(
        app.world_mut(),
        row((inner.named("A".to_string()), button(label("D"))))
            .named("A".to_string()),
    );
    app.update();
    assert_eq!(find(app.world_mut(), "A > B").unwrap().name, "B");
}

#[test]
fn a_request_sees_what_the_one_before_it_wrote() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    app.update();
    let mut request = |name: &str, action, data| {
        let node = find(app.world_mut(), name).unwrap().node;
        perform(app.world_mut(), node, action, data).unwrap();
    };
    for _ in 0..2 {
        request("Range", Action::Increment, None);
        request("Position > x", Action::Increment, None);
        request("Place", Action::Collapse, None);
    }
    for state in ["true", "false", "true"] {
        request("Lit", Action::SetValue, text(state));
    }
    let torch = app.world().resource::<Torch>();
    assert!((torch.range - 0.6).abs() < 1e-6, "{}", torch.range);
    assert!(torch.is_lit);
    let step = <f64 as crate::views::Number>::STEP;
    assert_eq!(torch.height, 1.5 + 2.0 * step);
    app.update();
    let place = find(app.world_mut(), "Place").unwrap();
    assert_eq!(place.expanded, Some(false));
}

#[test]
fn a_handler_performs_other_actions_of_its_control() {
    let mut app = app();
    let answer = |action| {
        move |world: &mut World, node, _: Option<&ActionData>| {
            perform(world, node, action, None)
                .map_err(|why| why.to_string())
        }
    };
    mount::<Plain>(
        app.world_mut(),
        button(label("Burn"))
            .on_activate(|world| {
                world.resource_mut::<Torch>().burnt += 1;
            })
            .answering(Action::Click, answer(Action::Click))
            .answering(Action::Increment, answer(Action::Click))
            .answering(Action::Decrement, answer(Action::Decrement)),
    );
    app.update();
    // A press performs a press, which the button answers itself.
    act(&mut app, "Burn", Action::Click, None).unwrap();
    act(&mut app, "Burn", Action::Increment, None).unwrap();
    assert_eq!(app.world().resource::<Torch>().burnt, 2);
    let why = "its handler of Decrement is running";
    for _ in 0..2 {
        let refused = act(&mut app, "Burn", Action::Decrement, None);
        assert!(refused.unwrap_err().ends_with(why));
    }
}

#[test]
fn a_checkbox_keeps_the_role_it_was_given() {
    let mut app = app();
    mount::<Plain>(
        app.world_mut(),
        checkbox(bind_resource(Torch::cursor().is_lit()))
            .named("Lit".to_string())
            .describing(|lit| lit.set_role(Role::Switch)),
    );
    app.update();
    act(&mut app, "Lit", Action::Click, None).unwrap();
    assert_eq!(shown(&mut app), "- switch \"Lit\" [checked]\n");
}

#[test]
fn a_row_with_a_context_menu_is_there_to_open_it() {
    let mut app = app();
    mount::<Plain>(
        app.world_mut(),
        row((label("Torch"),))
            .context_menu(|| (menu_item(label("Delete")),)),
    );
    app.update();
    let show = Action::ShowContextMenu;
    act(&mut app, "Torch", show, None).unwrap();
    assert!(find(app.world_mut(), "Delete").is_ok());
}

#[test]
fn of_controls_called_the_same_the_action_says_which() {
    let mut app = app();
    mount::<Plain>(
        app.world_mut(),
        column((
            button(label("Pause")),
            number_field(bind_resource(Torch::cursor().height()))
                .named("Pause".to_string()),
            button(label("Rules"))
                .describing(|tab| tab.set_role(Role::Tab)),
            column((
                label("In them"),
                column((button(label("Add")), button(label("Cut"))))
                    .named("Rules".to_string()),
            ))
            .named("Rules".to_string()),
        )),
    );
    app.update();
    let tree = read(app.world_mut());
    let role = |action| {
        find_for(&tree, &"Pause".into(), action)
            .map(|found| found.role)
    };
    assert_eq!(role(Action::SetValue), Ok(Role::SpinButton));
    assert_eq!(role(Action::Click), Ok(Role::Button));
    assert!(find_in(&tree, &"Pause".into()).is_err());
    let rules = find_group_in(&tree, &"Rules".into()).unwrap();
    assert_eq!(rules.role, Role::Group);
    assert_eq!(rules.children.len(), 2);
}

#[test]
fn what_is_in_a_clock_ticks() {
    let mut app = app();
    let clock = row((label("Tick 12"),));
    mount::<Plain>(
        app.world_mut(),
        column((
            clock.describing(|clock| {
                clock.set_live(accesskit::Live::Off);
            }),
            label("Paused"),
        )),
    );
    app.update();
    let ticking = read(app.world_mut())
        .iter()
        .map(|part| (part.name.clone(), part.is_ticking))
        .collect::<Vec<_>>();
    assert_eq!(
        ticking,
        [("Tick 12".into(), true), ("Paused".into(), false)]
    );
}

#[test]
fn what_is_behind_a_dialog_waits_for_it() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    let open = mount::<Plain>(
        app.world_mut(),
        popup(
            Rect::default(),
            (button(label("Close")).on_activate(|_| {}),),
        ),
    );
    app.update();

    let burn = find(app.world_mut(), "Burn").unwrap().node;
    let refused = perform(app.world_mut(), burn, Action::Click, None);
    assert!(matches!(refused, Err(Refused::Behind { .. })));
    act(&mut app, "Close", Action::Click, None).unwrap();

    // Of several, the one opened last is answered first.
    let newer = mount::<Plain>(
        app.world_mut(),
        popup(
            Rect::default(),
            (button(label("Sure")).on_activate(|_| {}),),
        ),
    );
    app.update();
    let mut request =
        |node, action| perform(app.world_mut(), node, action, None);
    let refused = request(open, Action::Collapse);
    assert!(matches!(refused, Err(Refused::Behind { .. })));
    request(newer, Action::Collapse).unwrap();
    request(open, Action::Collapse).unwrap();
    perform(app.world_mut(), burn, Action::Click, None).unwrap();
}

#[test]
fn a_dialog_is_over_what_is_drawn_where_it_is() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    let dialog = mount::<Plain>(
        app.world_mut(),
        popup(
            Rect::default(),
            (button(label("Close")).on_activate(|_| {}),),
        ),
    );
    let main = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    let other = app.world_mut().spawn(Window::default()).id();
    let camera = app
        .world_mut()
        .query_filtered::<Entity, With<Camera>>()
        .single(app.world())
        .unwrap();
    let computed =
        app.world().get::<Camera>(camera).unwrap().computed.clone();
    let half = |left| {
        Some(Viewport {
            physical_position: UVec2::new(left, 0),
            physical_size: UVec2::new(500, 1000),
            ..Viewport::default()
        })
    };
    app.world_mut().get_mut::<Camera>(camera).unwrap().viewport =
        half(0);
    let mut is_over = |window, left| {
        let camera = app
            .world_mut()
            .spawn((
                Camera2d,
                Camera {
                    computed: computed.clone(),
                    viewport: half(left),
                    order: 1,
                    ..Camera::default()
                },
                RenderTarget::Window(WindowRef::Entity(window)),
            ))
            .id();
        app.world_mut()
            .entity_mut(dialog)
            .insert(UiTargetCamera(camera));
        app.update();
        app.update();
        let burn = find(app.world_mut(), "Burn").unwrap().node;
        let done =
            perform(app.world_mut(), burn, Action::Click, None);
        matches!(done, Err(Refused::Behind { .. }))
    };
    // Its camera draws over that of the button, in the same window.
    assert!(is_over(main, 0));
    assert!(!is_over(main, 500), "the other half of the screen");
    assert!(!is_over(other, 0), "another window");
}

#[test]
fn a_menu_is_opened_and_its_rows_are_there() {
    let mut app = app();
    mount::<Plain>(
        app.world_mut(),
        menu_button("File", ["New", "Open"], |world, chosen| {
            world.resource_mut::<Torch>().wood = chosen + 10;
        }),
    );
    app.update();
    act(&mut app, "File", Action::Expand, None).unwrap();
    assert_eq!(
        shown(&mut app),
        "\
- button \"File\" [expanded]
- menu:
  - menuitem \"New\" [focused]
  - menuitem \"Open\"
"
    );
    act(&mut app, "Open", Action::Click, None).unwrap();
    assert_eq!(app.world().resource::<Torch>().wood, 11);
    assert_eq!(shown(&mut app), "- button \"File\" [collapsed]\n");
}

#[test]
fn what_is_scrolled_out_says_so_until_it_is_scrolled_to() {
    let mut app = app();
    let rows = (0..10)
        .map(|at| {
            button(frame().height(px(50.0)).width(px(50.0)))
                .shrink(0.0)
                .on_activate(|_| {})
                .named(format!("Row {at}"))
                .boxed()
        })
        .collect::<Vec<_>>();
    mount::<Plain>(
        app.world_mut(),
        scroll(rows).height(px(100.0)).gap(0.0),
    );
    app.update();
    let is_in_view = |app: &mut App, name: &str| {
        find(app.world_mut(), name).unwrap().is_in_view
    };
    assert!(is_in_view(&mut app, "Row 0"));
    assert!(!is_in_view(&mut app, "Row 7"));

    act(&mut app, "Row 7", Action::ScrollIntoView, None).unwrap();
    assert!(is_in_view(&mut app, "Row 7"));
    assert!(is_in_view(&mut app, "Row 6"));
    assert!(!is_in_view(&mut app, "Row 0"));
    act(&mut app, "Row 1", Action::ScrollIntoView, None).unwrap();
    assert!(is_in_view(&mut app, "Row 1"));
    assert!(!is_in_view(&mut app, "Row 7"));
}

#[test]
fn what_is_scrolled_to_is_clear_of_the_padding() {
    let mut app = app();
    let rows = (0..10)
        .map(|at| {
            button(frame().height(px(8.0)).width(px(50.0)))
                .shrink(0.0)
                .on_activate(|_| {})
                .named(format!("Row {at}"))
                .boxed()
        })
        .collect::<Vec<_>>();
    let area = scroll(rows)
        .height(px(60.0))
        .gap(0.0)
        .padding(UiRect::all(px(10.0)))
        .named("Rows".to_string());
    mount::<Plain>(app.world_mut(), area);
    app.update();
    let rect = |app: &mut App, name: &str| {
        find(app.world_mut(), name).unwrap().rect
    };
    for name in ["Row 7", "Row 1"] {
        act(&mut app, name, Action::ScrollIntoView, None).unwrap();
        let shown = rect(&mut app, "Rows").inflate(-10.0);
        let row = rect(&mut app, name);
        assert!(shown.contains(row.min) && shown.contains(row.max));
    }
}

#[test]
fn a_place_is_in_the_pixels_of_the_pointer_at_any_scale() {
    let mut app = laid_out_at(2.0);
    app.add_plugins(MenuPlugin).insert_resource(UiScale(1.5));
    mount::<Plain>(
        app.world_mut(),
        column((
            label("Above"),
            button(label("Burn"))
                .context_menu(|| (menu_item(label("Delete")),)),
        )),
    );
    app.update();
    let burn = find(app.world_mut(), "Burn").unwrap();
    // In physical pixels, of which the window has two in a logical
    // one.
    let drawn = |app: &App, node| {
        let size = app.world().get::<ComputedNode>(node);
        let at = app.world().get::<UiGlobalTransform>(node);
        Rect::from_center_size(
            at.unwrap().translation,
            size.unwrap().size(),
        )
    };
    let on_window = Rect {
        min: burn.rect.min * 2.0,
        max: burn.rect.max * 2.0,
    };
    let is_near = |a: Vec2, b: Vec2| a.distance(b) < 1.0;
    let burnt = drawn(&app, burn.node);
    assert!(is_near(on_window.min, burnt.min), "{on_window:?}");
    assert!(is_near(on_window.max, burnt.max), "{on_window:?}");

    let at = burn.rect.max;
    open_context_menu(app.world_mut(), burn.node, at);
    app.update();
    app.update();
    let menu = find(app.world_mut(), "Delete").unwrap().node;
    let popup = app.world().get::<ChildOf>(menu).unwrap().parent();
    let popup = drawn(&app, popup);
    assert!(is_near(popup.min, at * 2.0), "{popup:?} not at {at}");
}

/// The label and the value assistive technology reads on `node`.
fn published(
    app: &App,
    node: Entity,
) -> (Option<String>, Option<String>) {
    app.world().get::<AccessibilityNode>(node).map_or(
        (None, None),
        |described| {
            (
                described.label().map(str::to_string),
                described.value().map(str::to_string),
            )
        },
    )
}

#[test]
fn names_and_texts_are_published_for_a_screen_reader() {
    let mut app = app();
    mount::<Plain>(app.world_mut(), form());
    app.update();
    let burn = find(app.world_mut(), "Burn").unwrap().node;
    let wood = find(app.world_mut(), "Wood").unwrap().node;
    let burnt = find(app.world_mut(), "Burnt 0").unwrap().node;
    assert_eq!(published(&app, burn), (None, None));

    app.world().resource::<AccessibilityRequested>().set(true);
    app.update();
    let some = |text: &str| Some(text.to_string());
    assert_eq!(published(&app, burn), (some("Burn"), None));
    assert_eq!(published(&app, wood), (some("Wood"), some("Pine")));
    assert_eq!(published(&app, burnt), (None, some("Burnt 0")));

    // What is published is not read back as the control's own.
    app.world_mut().resource_mut::<Torch>().wood = 0;
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(published(&app, wood), (some("Wood"), some("Oak")));
    let found = find(app.world_mut(), "Wood").unwrap();
    assert_eq!(found.role, Role::ComboBox);
    assert_eq!(found.value, some("Oak"));
}

#[test]
fn what_is_published_goes_with_the_text() {
    let mut app = app();
    let name = || resource::<Torch, _>(|torch| torch.name.clone());
    mount::<Plain>(
        app.world_mut(),
        column((
            label(name()),
            button(label(name())).on_activate(|_| {}),
            frame().describing(|given| {
                given.set_role(Role::ComboBox);
                given.set_label("Wood");
                given.set_value("Oak");
            }),
        )),
    );
    app.update();
    let tree = read(app.world_mut());
    let [said, pressed, given] = [0, 1, 2].map(|at| tree[at].node);
    app.world().resource::<AccessibilityRequested>().set(true);
    let mut rename = |name: &str| {
        app.world_mut().resource_mut::<Torch>().name = name.into();
        for _ in 0..30 {
            app.update();
        }
        (published(&app, said).1, published(&app, pressed).0)
    };
    let some = |text: &str| Some(text.to_string());
    assert_eq!(rename("Old"), (some("Old"), some("Old")));
    assert_eq!(rename(""), (None, None));
    assert_eq!(rename("New"), (some("New"), some("New")));
    assert_eq!(published(&app, given), (some("Wood"), some("Oak")));
}

#[test]
fn the_changes_of_a_long_outline_are_the_lines_that_differ() {
    // Far more pairs of lines than can be compared, a few of which
    // are in the outline more than once.
    let lines = (0..30_000)
        .map(|at| match at % 100 {
            0 => "- text: Row\n".into(),
            _ => format!("- button \"Row {at}\"\n"),
        })
        .collect::<Vec<String>>();
    let mut changed = lines.clone();
    changed[1] = "- button \"First\"\n".into();
    changed[29_999] = "- button \"Last\"\n".into();
    let moved = changed.remove(10_001);
    changed.insert(20_001, moved);
    assert_eq!(
        changes(&lines.concat(), &changed.concat()),
        "\
- button \"Row 1\"
+ button \"First\"
- button \"Row 10001\"
+ button \"Row 10001\"
- button \"Row 29999\"
+ button \"Last\"
"
    );
    // No line of one is in the other.
    let other = lines.concat().replace("Row", "Column");
    let changed = changes(&lines.concat(), &other);
    assert_eq!(changed.lines().count(), 60_000);
}
