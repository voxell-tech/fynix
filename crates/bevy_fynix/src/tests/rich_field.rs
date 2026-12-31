//! A rich field laid out headless, frame by frame.

use bevy::app::{App, Last};
use bevy::asset::{AssetId, Assets};
use bevy::camera::visibility::{InheritedVisibility, Visibility};
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::Children;
use bevy::ecs::query::{Changed, Or};
use bevy::ecs::resource::Resource;
use bevy::ecs::system::{Query, ResMut};
use bevy::input_focus::{FocusCause, InputFocus, InputFocusPlugin};
use bevy::math::Vec2;
use bevy::picking::pointer::PointerButton;
use bevy::text::Font;
use bevy::time::{Real, Time};
use bevy::ui::{
    ComputedNode, Node, ScrollPosition, UiGlobalTransform, UiScale,
    px,
};

use super::Plain;
use super::layout::laid_out;
use crate::views::{
    Atom, FrameProps, Piece, RichField, frame, rich_field,
};
use crate::{ViewExt, mount};

const INTER: &[u8] =
    include_bytes!("../../../../assets/fonts/Inter.ttf");

fn chip(key: &str) -> Atom {
    Atom::new::<Plain>(key, key, || {
        frame().width(px(70.0)).height(px(20.0)).boxed()
    })
}

/// How high the box of a field's text is.
fn height(app: &App, root: Entity) -> f32 {
    let body = app.world().get::<Children>(root).unwrap()[0];
    let node = app.world().get::<ComputedNode>(body).unwrap();
    node.size().y * node.inverse_scale_factor()
}

#[test]
fn a_field_typed_into_every_frame_stops_growing_at_max_lines() {
    let mut app = laid_out();
    app.add_plugins(bevy::text::TextPlugin);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    let root = mount::<Plain>(
        app.world_mut(),
        rich_field()
            .max_lines(4)
            .content([
                Piece::Text("Look at ".into()),
                Piece::Atom(chip("a")),
                Piece::Text(" example!".into()),
            ])
            .width(px(420.0)),
    );
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(root, FocusCause::Pressed);
    app.update();
    let mut heights = Vec::new();
    for _ in 0..16 {
        app.world_mut()
            .get_mut::<RichField>(root)
            .unwrap()
            .insert_text("\n");
        app.update();
        heights.push(height(&app, root));
    }
    // Lines of 17, the one with the chip 20 high, and a frame for the
    // field to detect it has one line more than are visible.
    assert!(
        heights
            .iter()
            .all(|field_height| *field_height <= 3.0 + 5.0 * 17.0),
        "{heights:?}"
    );
    // Once the chip's line has scrolled away, four lines of text.
    assert!(
        heights[8..]
            .iter()
            .all(|field_height| *field_height == 4.0 * 17.0),
        "{heights:?}"
    );
}

#[test]
fn a_press_in_a_scrolled_field_places_the_caret_on_the_line_under_it()
{
    let mut app = laid_out();
    app.add_plugins(bevy::text::TextPlugin);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    // Ten lines of 7 bytes, `line 0` to `line 9`, 17 high.
    let text = (0..10)
        .map(|at| format!("line {at}"))
        .collect::<Vec<_>>()
        .join("\n");
    let root = mount::<Plain>(
        app.world_mut(),
        rich_field()
            .max_lines(4)
            .content([Piece::Text(text)])
            .width(px(420.0)),
    );
    for _ in 0..5 {
        app.update();
    }
    let body = app.world().get::<Children>(root).unwrap()[0];
    super::wheel(&mut app, body, -3.0);
    for _ in 0..40 {
        app.update();
    }
    let scrolled = app.world().get::<ScrollPosition>(body).unwrap().y;
    let text = app.world().get::<Children>(body).unwrap()[0];
    let top = {
        let node = app.world().get::<ComputedNode>(text).unwrap();
        let center =
            app.world().get::<UiGlobalTransform>(text).unwrap();
        center.affine().translation - node.size() / 2.0
    };

    let line = 7.0;
    let at = top + Vec2::new(20.0, line * 17.0 + 8.0);
    super::pointer_press(&mut app, root, PointerButton::Primary, at);
    app.update();

    let caret = app.world().get::<RichField>(root).unwrap().caret();
    assert!(
        caret.is_some_and(|at| (49..=55).contains(&at)),
        "{caret:?}"
    );
    assert_eq!(
        app.world().get::<ScrollPosition>(body).unwrap().y,
        scrolled
    );
}

#[test]
fn blank_lines_before_hidden_text_keep_their_height() {
    use crate::views::{Mark, MarkKind};
    let mut app = laid_out();
    app.add_plugins(bevy::text::TextPlugin);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    // Three blank lines, then `**bold**` with its stars hidden.
    let text = "Some text\n\n\n\n**bold**";
    let root = mount::<Plain>(
        app.world_mut(),
        rich_field()
            .content([Piece::Text(text.into())])
            .marks(|_: &str| {
                [13..15, 19..21]
                    .into_iter()
                    .map(|range| Mark {
                        range,
                        kind: MarkKind::Hidden {
                            reveal_range: 13..21,
                        },
                    })
                    .collect()
            })
            .width(px(420.0)),
    );
    for _ in 0..3 {
        app.update();
    }

    let body = app.world().get::<Children>(root).unwrap()[0];
    let text = app.world().get::<Children>(body).unwrap()[0];
    let block = app
        .world()
        .get::<bevy::text::ComputedTextBlock>(text)
        .unwrap();
    let heights = block
        .buffer()
        .lines()
        .map(|line| line.metrics().line_height)
        .collect::<Vec<_>>();
    assert_eq!(heights, [17.0; 5]);
}

#[test]
fn a_chip_position_is_stable_at_a_fractional_ui_scale() {
    for ui_scale in [0.8, 1.1] {
        let mut app = laid_out();
        app.add_plugins(bevy::text::TextPlugin);
        app.world_mut()
            .resource_mut::<Assets<Font>>()
            .insert(
                AssetId::default(),
                Font::from_bytes(INTER.to_vec()),
            )
            .unwrap();
        app.insert_resource(UiScale(ui_scale));
        // A chip whose height is no whole number of pixels at the
        // UI scale.
        let atom = Atom::new::<Plain>("a", "a", || {
            frame().width(px(70.0)).height(px(19.0)).boxed()
        });
        mount::<Plain>(
            app.world_mut(),
            rich_field()
                .content([
                    Piece::Text("Look at ".into()),
                    Piece::Atom(atom),
                    Piece::Text(" example!".into()),
                ])
                .width(px(420.0)),
        );
        for _ in 0..5 {
            app.update();
        }
        let mut drawn = Vec::new();
        for _ in 0..6 {
            app.update();
            let mut nodes = app
                .world_mut()
                .query::<(&ComputedNode, &UiGlobalTransform)>();
            let (_, center) = nodes
                .iter(app.world())
                .find(|(node, _)| {
                    (node.size().x * node.inverse_scale_factor()
                        - 70.0)
                        .abs()
                        < 1.0
                })
                .unwrap();
            drawn.push(center.affine().translation.y);
        }
        assert!(
            drawn.iter().all(|y| *y == drawn[0]),
            "{ui_scale}: {drawn:?}"
        );
    }
}

#[test]
fn an_empty_field_is_as_high_as_a_line() {
    let mut app = laid_out();
    app.add_plugins(bevy::text::TextPlugin);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    let root = mount::<Plain>(
        app.world_mut(),
        rich_field().placeholder("Ask anything").width(px(420.0)),
    );
    for _ in 0..3 {
        app.update();
    }
    let empty = height(&app, root);

    app.world_mut()
        .get_mut::<RichField>(root)
        .unwrap()
        .insert_text("x");
    for _ in 0..3 {
        app.update();
    }

    assert_eq!((empty, height(&app, root)), (17.0, 17.0));
}

#[test]
fn an_empty_field_is_as_high_as_its_placeholder() {
    let mut app = laid_out();
    app.add_plugins(bevy::text::TextPlugin);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    let mut height_of = |placeholder: &str, lines: usize| {
        let field = rich_field().placeholder(placeholder.to_owned());
        let field = field.max_lines(lines).width(px(200.0));
        let root = mount::<Plain>(app.world_mut(), field);
        for _ in 0..4 {
            app.update();
        }
        height(&app, root)
    };
    let long = "Write anything here, or ask somebody to write it";
    let one = height_of("Write", 4);
    let all = height_of(long, 4);
    assert!(all > 1.5 * one, "{all} beside {one}");
    assert_eq!(height_of(long, 1), one);
}

#[test]
fn a_field_with_a_text_does_not_scroll_over_its_placeholder() {
    let mut app = laid_out();
    app.add_plugins(bevy::text::TextPlugin);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    let long = "Write anything here, or ask somebody to write it";
    let field = rich_field().placeholder(long.to_owned());
    let field = field.max_lines(1).width(px(200.0));
    let root = mount::<Plain>(app.world_mut(), field);
    let overflow = |app: &mut App| {
        for _ in 0..4 {
            app.update();
        }
        let world = app.world();
        let body = world.get::<Children>(root).unwrap()[0];
        let node = world.get::<ComputedNode>(body).unwrap();
        crate::scroll::overflow(node).y
    };
    assert!(overflow(&mut app) > 10.0, "all of it can be read");
    let mut field = app.world_mut().get_mut::<RichField>(root);
    field.as_mut().unwrap().insert_text("x");
    assert_eq!(overflow(&mut app), 0.0);
}

#[test]
fn a_focused_field_at_rest_changes_only_when_its_caret_blinks() {
    #[derive(Resource, Default)]
    struct Changes(usize);

    type Rendered = Or<(
        Changed<Node>,
        Changed<ComputedNode>,
        Changed<UiGlobalTransform>,
        Changed<Visibility>,
        Changed<InheritedVisibility>,
    )>;

    fn count(
        nodes: Query<(), Rendered>,
        mut changes: ResMut<Changes>,
    ) {
        changes.0 = nodes.iter().count();
    }

    let mut app = laid_out();
    app.add_plugins((bevy::text::TextPlugin, InputFocusPlugin))
        .init_resource::<Changes>()
        .add_systems(Last, count);
    app.world_mut()
        .resource_mut::<Assets<Font>>()
        .insert(AssetId::default(), Font::from_bytes(INTER.to_vec()))
        .unwrap();
    let root = mount::<Plain>(
        app.world_mut(),
        rich_field()
            .content([
                Piece::Text("Look at ".into()),
                Piece::Atom(chip("a")),
            ])
            .width(px(420.0)),
    );
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(root, FocusCause::Pressed);
    let mut changed_at = Vec::new();
    let mut announced = Vec::new();
    // A frame takes 10 ms, and a caret blinks every 500.
    for frame in 0..200 {
        app.update();
        let is_settled = frame >= 20;
        if is_settled && app.world().resource::<Changes>().0 > 0 {
            changed_at
                .push(app.world().resource::<Time<Real>>().elapsed());
        }
        let field = app.world().get::<RichField>(root).unwrap();
        announced.extend(field.next_blink());
    }
    announced.dedup();
    // The last one announced is yet to come.
    announced.pop();
    assert_eq!(changed_at.len(), 3);
    assert_eq!(changed_at, announced);
}
