//! Running an action of a control.

use core::fmt;
use std::sync::Arc;

use accesskit::{Action, ActionData, Role, Toggled};
use bevy::a11y::AccessibilityNode;
use bevy::camera::{Camera, RenderTarget};
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::query::With;
use bevy::ecs::world::{EntityRef, World};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::math::{Rect, Vec2};
use bevy::text::{EditableText, TextReadWriteMode};
use bevy::ui::{
    ComputedNode, ComputedUiTargetCamera, Node, OverflowAxis,
    ScrollPosition, UiGlobalTransform,
};
use bevy::ui_widgets::{
    Activate, Button, MenuAction, MenuEvent, MenuItem,
};
use bevy::window::PrimaryWindow;

use super::locate::part_of;
use super::tree::{actions, is_disabled, is_focusable, visibility};
use super::{
    Accessible, ActionHandlers, Answer, read, read_under,
    requested_option, requested_state,
};
use crate::mounted::refresh;
use crate::scroll::{ScrollGoal, overflow};
use crate::views::open_order;

/// How much of what an area shows it scrolls by.
const PAGE: f32 = 0.9;

/// Why an action was not performed. Its text says what to do instead.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// The control is not there, or not shown.
    Gone(Entity),
    /// It is disabled.
    Disabled { control: String },
    /// A dialog drawn where it is has to be answered before it.
    Behind { control: String, dialog: String },
    /// It does not do that, but these.
    Unsupported {
        control: String,
        action: Action,
        actions: Vec<Action>,
    },
    /// It could not do it, for the reason it says.
    Failed { control: String, why: String },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone(node) => write!(
                f,
                "the control {node} is not there now: read the \
                 interface again"
            ),
            Self::Disabled { control } => {
                write!(f, "{control} is disabled")
            }
            Self::Behind { control, dialog } => {
                write!(f, "{control} is behind {dialog}")
            }
            Self::Unsupported {
                control,
                action,
                actions,
            } => {
                let actions = actions
                    .iter()
                    .map(|action| format!("{action:?}"))
                    .collect::<Vec<_>>();
                write!(f, "{control} does not answer {action:?}, ")?;
                if actions.is_empty() {
                    f.write_str("or anything else")
                } else {
                    write!(f, "but {}", actions.join(", "))
                }
            }
            Self::Failed { control, why } => {
                write!(f, "{control}: {why}")
            }
        }
    }
}

impl core::error::Error for Refused {}

/// Runs `action` of `node`, as assistive technology requests it. The
/// pointer stays where it is, and so does the focus unless the action
/// moves it.
///
/// Every control answers [`Action::ScrollIntoView`]. What activates
/// on a press answers [`Action::Click`], what takes the focus
/// [`Action::Focus`], and what scrolls the four that scroll it by a
/// page. What a press opens and closes answers [`Action::Expand`]
/// and [`Action::Collapse`], what it switches
/// [`Action::SetValue`] with `true` or `false`, and a group of radio
/// buttons that with the name of one. The rest is up to the handlers
/// of the control.
pub fn perform(
    world: &mut World,
    node: Entity,
    action: Action,
    data: Option<ActionData>,
) -> Result<(), Refused> {
    let control = check(world, node, action)?;
    let done = answered(world, node, action, data.as_ref())
        .or_else(|| inherent(world, node, action, data.as_ref()));
    match done {
        Some(done) => {
            done.map_err(|why| Refused::Failed { control, why })
        }
        None => Err(unanswered(world, node, action, control)),
    }
}

/// Why nothing answers `action` of `node`, which an outline writes as
/// `control`.
fn unanswered(
    world: &World,
    node: Entity,
    action: Action,
    control: String,
) -> Refused {
    let node = world.get_entity(node).ok();
    if node.is_some_and(|node| handler(&node, action).is_some()) {
        let why = format!("its handler of {action:?} is running");
        return Refused::Failed { control, why };
    }
    Refused::Unsupported {
        control,
        action,
        actions: node.map(|node| actions(&node)).unwrap_or_default(),
    }
}

/// Runs the handler of `node` for `action`, unless it has none or the
/// handler is what performs it.
fn answered(
    world: &mut World,
    node: Entity,
    action: Action,
    data: Option<&ActionData>,
) -> Option<Result<(), String>> {
    let mut handlers = world.get_mut::<ActionHandlers>(node)?;
    let answer = handlers
        .0
        .iter_mut()
        .find(|answer| answer.action == action)
        .filter(|answer| !answer.is_running)?;
    answer.is_running = true;
    let handler = Arc::clone(&answer.handler);
    let done = handler(world, node, data);
    // The node may be gone, or have another handler.
    if let Some(mut handlers) = world.get_mut::<ActionHandlers>(node)
        && let Some(answer) = handlers
            .0
            .iter_mut()
            .find(|answer| Arc::ptr_eq(&answer.handler, &handler))
    {
        answer.is_running = false;
    }
    Some(done)
}

/// The handler of `node` for `action`.
fn handler<'a>(
    node: &EntityRef<'a>,
    action: Action,
) -> Option<&'a Answer> {
    node.get::<ActionHandlers>()?
        .0
        .iter()
        .find(|answer| answer.action == action)
}

/// Whether [`perform`] would run `action` of `node` now, or else what
/// it would refuse it with. Only a handler knows whether it accepts
/// the data.
///
/// Whoever does the action themselves, on a control that does not
/// answer it, may go on after [`Refused::Unsupported`], but not after
/// the others.
pub fn allowed(
    world: &mut World,
    node: Entity,
    action: Action,
) -> Result<(), Refused> {
    let control = check(world, node, action)?;
    let is_answered = world.get_entity(node).is_ok_and(|node| {
        is_inherent(&node, action)
            || handler(&node, action)
                .is_some_and(|answer| !answer.is_running)
    });
    if is_answered {
        Ok(())
    } else {
        Err(unanswered(world, node, action, control))
    }
}

/// `node` as an outline writes it, unless nothing can be requested of
/// it now.
fn check(
    world: &mut World,
    node: Entity,
    action: Action,
) -> Result<String, Refused> {
    // What another request in this frame wrote.
    refresh(world, node);
    if visibility(world, node) != Some(true) {
        return Err(Refused::Gone(node));
    }
    let ancestors = ancestors(world, node);
    let tree = read(world);
    let control = written(&tree, node)
        .unwrap_or_else(|| format!("the control {node}"));
    if action != Action::ScrollIntoView
        && world
            .get_entity(node)
            .is_ok_and(|entity| is_disabled(&entity))
    {
        return Err(Refused::Disabled { control });
    }
    if let Some(dialog) = dialog_over(world, &tree, &ancestors) {
        return Err(Refused::Behind { control, dialog });
    }
    if is_write(action)
        && world.get::<TextReadWriteMode>(node)
            == Some(&TextReadWriteMode::ReadOnly)
    {
        let why = "it is read-only".into();
        return Err(Refused::Failed { control, why });
    }
    Ok(control)
}

/// Whether `action` changes the text of a field.
fn is_write(action: Action) -> bool {
    matches!(
        action,
        Action::SetValue
            | Action::ReplaceSelectedText
            | Action::Increment
            | Action::Decrement
    )
}

/// The dialog in `tree` that has to be answered before the node with
/// these `ancestors`, as an outline writes it: of those drawn where
/// the node is, the one opened last.
fn dialog_over(
    world: &mut World,
    tree: &[Accessible],
    ancestors: &[Entity],
) -> Option<String> {
    let mut dialogs = world
        .query::<(Entity, &AccessibilityNode)>()
        .iter(world)
        .filter(|(_, described)| described.is_modal())
        .filter_map(|(dialog, _)| {
            Some((dialog, written(tree, dialog)?))
        })
        .collect::<Vec<_>>();
    let node = ancestors.first().copied();
    dialogs.retain(|(dialog, _)| {
        node.is_none_or(|node| !is_apart(world, *dialog, node))
    });
    let around = ancestors.iter().find(|ancestor| {
        dialogs.iter().any(|(dialog, _)| dialog == *ancestor)
    });
    dialogs.sort_by_key(|(dialog, _)| open_order(world, *dialog));
    let (newest, control) = dialogs.pop()?;
    let is_over = match around {
        None => true,
        Some(_) if ancestors.contains(&newest) => false,
        // When an app's own dialog was opened is not known, unless
        // the newest is in it.
        Some(&around) => {
            open_order(world, around).is_some()
                || self::ancestors(world, newest).contains(&around)
        }
    };
    is_over.then_some(control)
}

/// Whether `one` and `other` are drawn to different windows, or to
/// parts of one that do not overlap, as the halves of a split screen.
/// What has not been laid out is not apart from anything.
fn is_apart(world: &mut World, one: Entity, other: Entity) -> bool {
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .iter(world)
        .next();
    let drawn_to = |node| {
        let camera =
            world.get::<ComputedUiTargetCamera>(node)?.get()?;
        let target =
            world.get::<RenderTarget>(camera)?.normalize(window)?;
        let camera = world.get::<Camera>(camera)?;
        Some((target, camera.physical_viewport_rect()?))
    };
    match (drawn_to(one), drawn_to(other)) {
        (Some((one, area)), Some((other, other_area))) => {
            one != other || area.intersect(other_area).is_empty()
        }
        _ => false,
    }
}

/// `node` in `tree`, as an outline writes it.
fn written(tree: &[Accessible], node: Entity) -> Option<String> {
    part_of(tree, node).map(Accessible::to_string)
}

/// `node` and what it is in, from the inside out. Empty when it does
/// not exist.
fn ancestors(world: &World, node: Entity) -> Vec<Entity> {
    let mut found = Vec::new();
    let mut next = world.get_entity(node).is_ok().then_some(node);
    while let Some(node) = next {
        found.push(node);
        next = world.get::<ChildOf>(node).map(ChildOf::parent);
    }
    found
}

/// Whether `node` answers `action`.
pub(super) fn answers(node: &EntityRef, action: Action) -> bool {
    is_inherent(node, action) || handler(node, action).is_some()
}

/// Whether `node` answers `action` with no handler for it.
fn is_inherent(node: &EntityRef, action: Action) -> bool {
    let scrolls = |x: bool| {
        node.contains::<ScrollPosition>()
            && node.get::<Node>().is_some_and(|node| {
                let axis =
                    if x { node.overflow.x } else { node.overflow.y };
                axis == OverflowAxis::Scroll
            })
    };
    match action {
        Action::Click => {
            node.contains::<Button>()
                || node.contains::<MenuItem>()
                || node.contains::<EditableText>()
        }
        Action::Focus => is_focusable(node),
        Action::ScrollIntoView => true,
        Action::ScrollUp | Action::ScrollDown => scrolls(false),
        Action::ScrollLeft | Action::ScrollRight => scrolls(true),
        Action::Expand | Action::Collapse => {
            is_clicked(node)
                && described(node)
                    .is_some_and(|node| node.is_expanded().is_some())
        }
        Action::SetValue => {
            described(node).is_some_and(|described| {
                described.role() == Role::RadioGroup
                    || is_clicked(node)
                        && described.toggled().is_some()
            })
        }
        _ => false,
    }
}

fn described<'a>(
    node: &EntityRef<'a>,
) -> Option<&'a accesskit::Node> {
    node.get::<AccessibilityNode>().map(|node| &node.0)
}

fn is_clicked(node: &EntityRef) -> bool {
    node.contains::<Button>()
        || node.contains::<MenuItem>()
        || handler(node, Action::Click).is_some()
}

/// Has `node` switched on or off, or the option of a group chosen, by
/// as many presses as that takes.
fn switch(
    world: &mut World,
    node: Entity,
    data: Option<&ActionData>,
) -> Result<(), String> {
    let click = |world: &mut World, node| {
        perform(world, node, Action::Click, None)
            .map_err(|why| why.to_string())
    };
    let (role, now) = world
        .get::<AccessibilityNode>(node)
        .map(|node| (node.role(), node.toggled()))
        .unwrap_or_default();
    if role == Role::RadioGroup {
        let mut options = Vec::new();
        radios(read_under(world, node), &mut options);
        let names = options
            .iter()
            .map(|option| option.name.clone())
            .collect::<Vec<_>>();
        let chosen = requested_option(data, &names)?;
        return click(world, options[chosen].node);
    }
    let presses = match (requested_state(data)?, now) {
        (true, Some(Toggled::True))
        | (false, Some(Toggled::False)) => 0,
        (false, _) if role == Role::RadioButton => {
            return Err("choose another of its group instead".into());
        }
        // A press turns what is mixed on.
        (false, Some(Toggled::Mixed)) => 2,
        _ => 1,
    };
    (0..presses).try_for_each(|_| click(world, node))
}

/// Every radio button in `tree`.
fn radios(tree: Vec<Accessible>, found: &mut Vec<Accessible>) {
    for mut part in tree {
        radios(core::mem::take(&mut part.children), found);
        if part.role == Role::RadioButton {
            found.push(part);
        }
    }
}

/// Runs `action` of a `node` with no handler for it, if it answers
/// it.
fn inherent(
    world: &mut World,
    node: Entity,
    action: Action,
    data: Option<&ActionData>,
) -> Option<Result<(), String>> {
    let entity = world.get_entity(node).ok()?;
    if !is_inherent(&entity, action) {
        return None;
    }
    let activates =
        entity.contains::<Button>() || entity.contains::<MenuItem>();
    match action {
        Action::Click if activates => {
            world.trigger(Activate { entity: node });
            // A menu closes after a choice, as after a click or
            // Enter.
            if world.get::<MenuItem>(node).is_some() {
                for action in
                    [MenuAction::FocusRoot, MenuAction::CloseAll]
                {
                    world.trigger(MenuEvent {
                        source: node,
                        action,
                    });
                }
            }
        }
        Action::Click | Action::Focus => {
            world
                .get_resource_mut::<InputFocus>()?
                .set(node, FocusCause::Navigated);
        }
        Action::ScrollIntoView => scroll_into_view(world, node),
        Action::ScrollUp => scroll_page(world, node, Vec2::NEG_Y),
        Action::ScrollDown => scroll_page(world, node, Vec2::Y),
        Action::ScrollLeft => scroll_page(world, node, Vec2::NEG_X),
        Action::ScrollRight => scroll_page(world, node, Vec2::X),
        Action::Expand | Action::Collapse => {
            let is_open = described(&entity)?.is_expanded()?;
            if is_open != (action == Action::Expand) {
                let clicked =
                    perform(world, node, Action::Click, None);
                return Some(clicked.map_err(|why| why.to_string()));
            }
        }
        Action::SetValue => return Some(switch(world, node, data)),
        _ => return None,
    }
    Some(Ok(()))
}

fn scroll_page(world: &mut World, node: Entity, way: Vec2) {
    let Some(computed) = world.get::<ComputedNode>(node) else {
        return;
    };
    let page =
        computed.size() * computed.inverse_scale_factor() * PAGE;
    scroll_by(world, node, way * page);
}

/// Scrolls `area` by `delta` at once, no further than its ends.
/// Returns how far it went.
fn scroll_by(world: &mut World, area: Entity, delta: Vec2) -> Vec2 {
    let Some(max) = world.get::<ComputedNode>(area).map(overflow)
    else {
        return Vec2::ZERO;
    };
    let Ok(mut entity) = world.get_entity_mut(area) else {
        return Vec2::ZERO;
    };
    let Some(before) = entity.get::<ScrollPosition>().map(|at| **at)
    else {
        return Vec2::ZERO;
    };
    let to = (before + delta).clamp(Vec2::ZERO, max);
    if let Some(mut position) = entity.get_mut::<ScrollPosition>() {
        **position = to;
    }
    if let Some(mut goal) = entity.get_mut::<ScrollGoal>() {
        *goal = ScrollGoal::default();
    }
    to - before
}

/// Scrolls each area `node` is in, as little as shows all of it.
fn scroll_into_view(world: &mut World, node: Entity) {
    // `part` of a node, from its centre in physical pixels, where
    // that is in its window in logical ones.
    let place =
        |world: &World,
         node: Entity,
         part: fn(&ComputedNode, &Node) -> Rect| {
            let computed = world.get::<ComputedNode>(node)?;
            let transform = world.get::<UiGlobalTransform>(node)?;
            let part = part(computed, world.get::<Node>(node)?);
            let centre = transform.affine().translation;
            let scale = computed.inverse_scale_factor();
            Some(Rect {
                min: (part.min + centre) * scale,
                max: (part.max + centre) * scale,
            })
        };
    let Some(mut target) =
        place(world, node, |computed, _| computed.border_box())
    else {
        return;
    };
    for area in ancestors(world, node).into_iter().skip(1) {
        let Some(scrolls) = world.get::<Node>(area).map(|node| {
            let does = |axis| axis == OverflowAxis::Scroll;
            Vec2::new(
                f32::from(u8::from(does(node.overflow.x))),
                f32::from(u8::from(does(node.overflow.y))),
            )
        }) else {
            continue;
        };
        if scrolls == Vec2::ZERO {
            continue;
        }
        let Some(view) = place(world, area, |computed, node| {
            computed.resolve_clip_rect(
                node.overflow,
                node.overflow_clip_margin,
            )
        }) else {
            continue;
        };
        // Its start stays in view when it does not fit.
        let past_end = (target.max - view.max).max(Vec2::ZERO);
        let delta = past_end.min(target.min - view.min) * scrolls;
        let moved = scroll_by(world, area, delta);
        target.min -= moved;
        target.max -= moved;
    }
}
