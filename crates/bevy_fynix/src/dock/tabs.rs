//! A leaf's tab bar: a scrolling row of tabs and the "+" button.

use bevy::asset::Handle;
use bevy::camera::visibility::Visibility;
use bevy::color::Color;
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::query::{Has, With};
use bevy::ecs::resource::Resource;
use bevy::ecs::system::Query;
use bevy::ecs::world::World;
use bevy::image::Image;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::math::{Rect, Vec2};
use bevy::picking::Pickable;
use bevy::ui::{
    AlignItems, BorderRadius, ComputedNode, FlexDirection,
    JustifyContent, Overflow, ScrollPosition, UiGlobalTransform,
    UiRect, percent, px,
};
use bevy::ui_widgets::MenuButton;
use bevy::window::SystemCursorIcon;

use super::registry::DockRegistry;
use super::tree::{DockTabEntry, DockTree, NodeId, TabId};
use super::{DockTokens, popup};
use crate::accessibility::{
    AccessibleExt, Role, ShownOnHover, describe,
};
use crate::cursor::EntityCursor;
use crate::interact::InteractExt;
use crate::prop::{derived, keyed, resource};
use crate::scroll::{
    OwnScrollbar, ScrollGoal, ScrollbarStyle, ScrollbarVisibility,
    overflow,
};
use crate::state::Hovered;
use crate::tokens::Tone;
use crate::views::{
    BehaviorExt, Frame, FrameProps, Icon, Label, ListWidth, Parts,
    button, describe_opener, frame, icon, label, list, row, scroll,
    tint, tint_to, tinted_icon,
};
use crate::{AnyView, Bevy, Cx, ScopedExt, StateExt, ViewExt, each};

/// The icons of the dock's own buttons, inserted by the app. A button
/// whose icon is `None`, or the whole resource, shows text instead:
/// "x" to close and "+" to add.
#[derive(Resource, Clone, Debug, Default)]
pub struct DockIcons {
    /// The cross on a tab that closes it.
    pub close: Option<Handle<Image>>,
    /// The plus ending a bar that opens the window list.
    pub add: Option<Handle<Image>>,
}

/// On the root node of a tab.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockTab {
    pub leaf: NodeId,
    pub tab: TabId,
}

/// On the root node of the tab an area shows, for state rules to
/// depend on.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ActiveTab;

/// On the node containing the tabs of a bar, whose children are the
/// tabs.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct TabRow {
    pub leaf: NodeId,
}

/// On a [`TabRow`]: its active tab at the last layout.
#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct LastActive {
    tab: Option<Entity>,
    is_in_view: bool,
    /// Where the row was scrolled to.
    scrolled_to: Vec2,
}

/// On the "+" button at the end of a bar.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct AddButton;

/// On the pill of a tab that the app lights, a descendant of the
/// tab's [`DockTab`] node. It is hidden until the app shows it.
#[derive(Component, Clone, Copy, Debug)]
pub struct TabBadge;

/// On the label inside a [`TabBadge`], whose text the app sets to the
/// count the badge shows.
#[derive(Component, Clone, Copy, Debug)]
pub struct TabBadgeCount;

/// On the close button of a tab.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct CloseButton;

/// Shows each close button while its tab is hovered. Hidden nodes
/// keep their space and are not picked.
pub(super) fn show_close(
    tabs: Query<Has<Hovered>, With<DockTab>>,
    parents: Query<&ChildOf>,
    mut buttons: Query<(Entity, &mut Visibility), With<CloseButton>>,
) {
    for (button, mut visibility) in &mut buttons {
        let hovered = parents
            .iter_ancestors(button)
            .find_map(|ancestor| tabs.get(ancestor).ok())
            .unwrap_or(false);
        let want = if hovered {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(want);
    }
}

/// Scrolls each bar to a tab that becomes active, and keeps the
/// active tab in view until the user scrolls it out.
pub(super) fn follow_active(
    tabs: Query<
        (Entity, &ChildOf, &ComputedNode, &UiGlobalTransform),
        With<ActiveTab>,
    >,
    mut rows: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &mut ScrollPosition,
        &mut ScrollGoal,
        &mut LastActive,
    )>,
) {
    for (tab, row, computed, transform) in &tabs {
        let Ok((view, origin, mut position, mut goal, mut last)) =
            rows.get_mut(row.parent())
        else {
            continue;
        };
        if computed.is_empty() || view.is_empty() {
            continue;
        }
        // Where the centre of the tab is from the centre of the row,
        // without the scale of the views around them.
        let Some(inverse) = origin.try_inverse() else {
            continue;
        };
        let centre = inverse.transform_point2(transform.translation);
        let min = centre
            + (view.size() - computed.size()) / 2.0
            + view.scroll_position;
        // The size of a physical pixel, which a layout rounds to.
        let scale = view.inverse_scale_factor();
        let place = Rect {
            min: min * scale,
            max: (min + computed.size()) * scale,
        };
        let offset =
            goal.offset_to(&position, place, view.size() * scale);
        let is_in_view = offset.abs().max_element() <= scale;
        let is_followed = last.tab != Some(tab)
            || last.is_in_view
                && last.scrolled_to
                    == goal.target_position(&position);
        if is_followed && !is_in_view {
            let max = overflow(view);
            goal.scroll_by(&mut position, offset, max, true);
        }
        if is_followed || is_in_view {
            goal.leave_end();
        }
        *last = LastActive {
            tab: Some(tab),
            is_in_view: is_followed || is_in_view,
            scrolled_to: goal.target_position(&position),
        };
    }
}

/// The bar of `leaf`.
pub(super) fn bar<T: DockTokens>(leaf: NodeId) -> AnyView<Bevy, T> {
    AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
        let height = cx.theme().row_height();
        let fill = cx.theme().panel();
        let gap = cx.theme().tab_gap();
        // Concentric with the area's corners across its border, which
        // a clip does not round.
        let corner = px((cx.theme().dock_radius()
            - cx.theme().dock_border())
        .max(0.0));
        let tabs = each(
            resource::<DockTree, _>(move |tree| {
                tree.leaf(leaf)
                    .map(|leaf| leaf.windows.clone())
                    .unwrap_or_default()
            }),
            |tab| tab.id,
            move |tab| self::tab(leaf, tab),
        )
        .within(
            scroll(())
                // A bar would lie over the tabs.
                .with((
                    TabRow { leaf },
                    LastActive::default(),
                    OwnScrollbar(ScrollbarStyle {
                        visibility: ScrollbarVisibility::Hidden,
                        ..Default::default()
                    }),
                ))
                .no_edge_fade()
                .direction(FlexDirection::Row)
                .overflow(Overflow::scroll_x())
                .gap(gap)
                .height(percent(100.0))
                // Narrower than its tabs before the actions are.
                .shrink(1.0)
                .min_width(px(0.0))
                .align(AlignItems::Center)
                .describing(|described| {
                    described.set_role(Role::TabList);
                }),
        );
        // The shown window's actions, at the bar's end. Keyed on the
        // shown window only when it has actions, so a switch between
        // windows without them rebuilds nothing.
        let mut tree = resource::<DockTree, _>(|_| ());
        let shown = derived(move |world: &World| {
            let found = world.resource::<DockTree>().leaf(leaf)?;
            let active = found.active?;
            let window = &found
                .windows
                .iter()
                .find(|tab| tab.id == active)?
                .window_id;
            world
                .get_resource::<DockRegistry<T>>()?
                .get(window)?
                .has_actions()
                .then(|| window.clone())
        })
        .when(move |world| tree.changed(world));
        let actions = keyed(shown, |window| {
            let window = window.clone();
            AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
                let actions = window.as_ref().and_then(|window| {
                    cx.world
                        .get_resource::<DockRegistry<T>>()
                        .and_then(|registry| registry.get(window))
                        .and_then(|kind| kind.build_actions())
                });
                match actions {
                    Some(actions) => cx.build(actions),
                    None => cx.build(row(())),
                }
            })
        })
        .within(
            row(())
                .grow(1.0)
                .shrink(0.0)
                .height(percent(100.0))
                .align(AlignItems::Center)
                .justify(JustifyContent::End),
        );
        cx.build(
            row((tabs, add(leaf), actions))
                .gap(0.0)
                .width(percent(100.0))
                .height(px(height))
                .shrink(0.0)
                .align(AlignItems::Center)
                .fill(fill)
                .corners(BorderRadius::top(corner)),
        )
    })
}

/// The rules of the active tab: a fill, and its text and icons lit.
fn active_rules<T: DockTokens>(cx: &mut Cx<'_, Bevy, T>) {
    cx.set::<Label>(|label, _| label.tone(Tone::Body));
    cx.set::<Icon>(|icon, _| icon.tone(Tone::Body));
    cx.root(|cx| {
        cx.set::<Frame>(|frame, theme: &T| {
            frame.fill(theme.current())
        });
    });
}

/// The rules of a hovered tab.
fn hovered<T: DockTokens>(cx: &mut Cx<'_, Bevy, T>) {
    cx.root(|cx| {
        cx.set::<Frame>(|frame, theme: &T| frame.fill(theme.hover()));
    });
}

/// One tab: its icon, its name and a close button. A click makes it
/// active. It is dim and unfilled until it is.
fn tab<T: DockTokens>(
    leaf: NodeId,
    entry: &DockTabEntry,
) -> AnyView<Bevy, T> {
    let DockTabEntry { window_id, id } = entry.clone();
    AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
        let kind = cx
            .world
            .get_resource::<DockRegistry<T>>()
            .and_then(|registry| registry.get(&window_id));
        let name = kind.map_or_else(
            || window_id.clone(),
            |kind| kind.name.clone(),
        );
        let title = name.clone();
        let image = kind.and_then(|kind| kind.icon.clone());
        let subtitle = kind.and_then(|kind| kind.build_subtitle());
        let mut parts = Vec::new();
        if let Some(image) = image {
            parts.push(icon(image).boxed());
        }
        parts.push(label(name).bold(true).wrap(false).boxed());
        if let Some(subtitle) = subtitle {
            parts.push(subtitle);
        }
        parts.push(badge(cx.theme().small_size()));
        parts.push(close(id));

        let padding = cx.theme().tab_padding();
        let tab = button(row(parts).align(AlignItems::Center))
            .fill(Color::NONE)
            .padding(UiRect::horizontal(px(padding)))
            .height(percent(100.0))
            .shrink(0.0)
            .tagged(DockTab { leaf, tab: id })
            .tagged(EntityCursor(SystemCursorIcon::Grab))
            .on_activate(move |world| {
                world.resource_mut::<DockTree>().set_active(leaf, id);
            })
            .when::<ActiveTab, _>(active_rules::<T>)
            .when::<Hovered, _>(hovered::<T>)
            .toned(Tone::Dim);
        // Marked from the start when its area shows it, so it is
        // drawn lit at the first write.
        let is_active =
            cx.world.resource::<DockTree>().active(leaf) == Some(id);
        let node = if is_active {
            cx.build(tab.spawned_with(ActiveTab))
        } else {
            cx.build(tab)
        };
        describe(cx.world, node, |described| {
            described.set_role(Role::Tab);
            described.set_label(title);
        });
        // Marks the tab while its area shows it.
        cx.effect(
            node,
            resource::<DockTree, _>(move |tree| {
                tree.active(leaf) == Some(id)
            })
            .into(),
            |world, node, &active| {
                describe(world, node, |described| {
                    described.set_selected(active);
                });
                let Ok(mut entity) = world.get_entity_mut(node)
                else {
                    return;
                };
                if active {
                    if !entity.contains::<ActiveTab>() {
                        entity.insert(ActiveTab);
                    }
                } else {
                    entity.remove::<ActiveTab>();
                }
            },
        );
        node
    })
}

/// The pill on a tab for the app to light when what the tab shows
/// requires attention, with a count in it: a round-ended frame as
/// high as the tab's text, as wide as its count, unfilled, with no
/// count and hidden until the app sets all three. It keeps its layout
/// space while hidden, so the tab does not grow when it shows.
fn badge<T: DockTokens>(size: f32) -> AnyView<Bevy, T> {
    AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
        let height = size * 1.25;
        let count = label(String::new())
            .size(size * 0.8)
            .bold(true)
            .tone(Tone::OnAccent)
            .wrap(false)
            .tagged(TabBadgeCount)
            .tagged(Pickable::IGNORE);
        cx.build(
            row((count,))
                .align(AlignItems::Center)
                .min_width(px(height))
                .height(px(height))
                .padding(UiRect::horizontal(px(height * 0.3)))
                .margin(UiRect::left(px(size * 0.5)))
                .shrink(0.0)
                .corners(BorderRadius::all(px(height / 2.0)))
                .fill(Color::NONE)
                .spawned_with((
                    TabBadge,
                    Visibility::Hidden,
                    Pickable::IGNORE,
                )),
        )
    })
}

/// The button closing `tab`: a small [`tinted_icon`] in its tab's
/// tone that turns critical under the pointer, or the text "x" in the
/// same look while the app sets no icon.
fn close<T: DockTokens>(tab: TabId) -> AnyView<Bevy, T> {
    AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
        let image = cx
            .world
            .get_resource::<DockIcons>()
            .and_then(|icons| icons.close.clone());
        let size = cx.theme().small_size();
        let padding =
            UiRect::horizontal(px(cx.theme().tab_padding() / 2.0));
        let remove = move |world: &mut World| {
            world.resource_mut::<DockTree>().remove_tab(tab);
        };
        let initial = (CloseButton, ShownOnHover, Visibility::Hidden);
        match image {
            Some(image) => cx.build(
                tinted_icon(image)
                    .size(size)
                    .hover(Tone::Critical)
                    .padding(padding)
                    .on_activate(remove)
                    .named("Close".to_string())
                    .spawned_with(initial),
            ),
            None => cx.build(
                button(label("x").size(size))
                    .padding(padding)
                    .on_activate(remove)
                    .rules(tint_to(Tone::Critical))
                    .named("Close".to_string())
                    .spawned_with(initial),
            ),
        }
    })
}

/// The "+" button of a bar, opening the list of windows to add: a
/// [`tinted_icon`], or the text "+" in the same look while the app
/// sets no icon.
fn add<T: DockTokens>(leaf: NodeId) -> AnyView<Bevy, T> {
    AnyView::new(move |cx: &mut Cx<'_, Bevy, T>| {
        let image = cx
            .world
            .get_resource::<DockIcons>()
            .and_then(|icons| icons.add.clone());
        let padding =
            UiRect::horizontal(px(cx.theme().tab_padding()));
        let width = ListWidth::Fixed(cx.theme().menu_min_width());
        let positions = popup::placements(cx.theme().menu_padding());
        let tag = AddButton;
        let root =
            cx.build(frame().height(percent(100.0)).shrink(0.0));
        let button = cx.under(root, |cx| {
            let button = match image {
                Some(image) => cx.build(
                    tinted_icon(image)
                        .padding(padding)
                        .height(percent(100.0))
                        .tagged(tag),
                ),
                None => cx.build(
                    button(label("+"))
                        .padding(padding)
                        .height(percent(100.0))
                        .tagged(tag)
                        .rules(tint),
                ),
            };
            cx.world
                .entity_mut(button)
                .insert((MenuButton, TabIndex(0)));
            cx.build(list(
                root,
                button,
                width,
                positions,
                move |world: &World| {
                    popup::rows::<T>(world, leaf, root)
                },
            ));
            describe_opener(cx, root, button, Role::Button);
            describe(cx.world, button, |described| {
                described.set_label("Add a tab");
            });
            button
        });
        cx.world.entity_mut(root).insert(Parts::new(button));
        root
    })
}
