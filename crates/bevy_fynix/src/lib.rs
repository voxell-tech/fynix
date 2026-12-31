#![doc = include_str!("../README.md")]

pub mod accessibility;
pub mod backend;
pub mod cursor;
pub mod dock;
pub mod icons;
mod interactive;
pub mod leave;
pub mod modifier;
pub mod mounted;
pub mod patch;
pub mod prop;
pub mod scroll;
pub mod shortcut;
pub mod state;
pub mod style;
mod tab;
pub mod tokens;
pub mod transition;
pub mod views;
pub mod visual;

#[cfg(test)]
mod tests;

use core::marker::PhantomData;

pub use accessibility::{Accessible, AccessibleExt, Locator};
pub use backend::{Bevy, Unmounted};
use bevy::app::{App, Plugin, PostUpdate, Update};
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::entity::Entity;
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::common_conditions::resource_exists;
use bevy::ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy::ecs::world::World;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{InputFocus, InputFocusSystems};
use bevy::text::EditableTextSystems;
use bevy::ui_widgets::MenuFocusSystem;
pub use cursor::{CursorPlugin, EntityCursor, OverrideCursor};
pub use fynix::{
    AnyView, Cx, Element, Layered, Matched, ScopedExt, Styled, View,
    ViewExt, ViewSeq,
};
pub use fynix_interact as interact;
pub use leave::{Collapsing, Entering, Entrances, Held, Leaving};
pub use modifier::ModifierExt;
pub use mounted::Mounts;
pub use prop::{
    Binding, Derived, Each, Keyed, Prop, Signal, Write,
    bind_component, bind_resource, component, derived, each,
    every_frame, keyed, resource,
};
pub use state::{DirtyNodes, Dragging, State, StateExt, hidden, own};
pub use style::{Style, style};
pub use transition::{
    BevyMarker, ReducedMotion, ReducedMotionCursor,
};
pub use views::TooltipTiming;
pub use visual::Visual;

/// The theme views are built with, as a resource.
#[derive(Resource)]
pub struct Theme<T>(pub T);

/// Keeps every mounted view's bound props in sync with the world.
/// The app inserts [`Theme<T>`] itself, and may do so late, once the
/// theme has loaded: until then nothing is updated, and nothing may
/// be mounted. An app may add one per theme it builds views with.
pub struct FynixPlugin<T>(PhantomData<fn() -> T>);

impl<T> Default for FynixPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: Send + Sync + 'static> Plugin for FynixPlugin<T> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CorePlugin>() {
            app.add_plugins(CorePlugin);
        }
        app.init_resource::<Mounts<T>>()
            .init_resource::<mounted::Pending<T>>()
            .add_systems(
                Update,
                mounted::update::<T>
                    .run_if(resource_exists::<Theme<T>>)
                    .in_set(FynixSystems::Mount),
            );
        app.world_mut()
            .resource_mut::<mounted::Themes>()
            .0
            .push(mounted::ThemeFns::of::<T>());
    }
}

/// The steps of an update, in order. An app that restyles what fynix
/// builds, such as giving tagged labels a face, runs after
/// [`FynixSystems::Mount`], so a view built this frame is drawn
/// restyled in the same frame.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FynixSystems {
    /// Before views are built: timers and what they read.
    Prepare,
    /// Views are built and patched.
    Mount,
    /// After [`Mount`](Self::Mount): text inputs sync and entrances
    /// clear.
    PostMount,
}

/// What every theme's [`FynixPlugin`] shares, added once.
struct CorePlugin;

impl Plugin for CorePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CursorPlugin>() {
            app.add_plugins(CursorPlugin);
        }
        app.add_plugins((
            accessibility::plugin,
            icons::plugin,
            shortcut::plugin,
            scroll::plugin,
            views::popup_plugin,
            views::button_plugin,
            views::virtual_list_plugin,
            views::atom_plugin,
            views::rich_field_plugin,
            views::one_line_plugin,
        ))
        .init_resource::<InputFocus>()
        .init_resource::<Unmounted>()
        .init_resource::<DirtyNodes>()
        .init_resource::<mounted::ChangedIdentities>()
        .init_resource::<mounted::Themes>()
        .init_resource::<ReducedMotion>()
        .init_resource::<Entrances>()
        .init_resource::<TooltipTiming>()
        .add_observer(backend::queue_unmounted)
        .add_observer(views::activated)
        .add_observer(views::press_source)
        .add_observer(views::close_on_outside_press)
        .add_observer(views::close_on_escape)
        .add_observer(views::toggle_dropdown)
        .add_observer(views::dismiss_context_menu)
        .add_observer(tab::tab)
        .configure_sets(
            Update,
            (
                FynixSystems::Prepare,
                FynixSystems::Mount,
                FynixSystems::PostMount,
            )
                .chain(),
        )
        .add_systems(
            Update,
            views::tick_tooltips.in_set(FynixSystems::Prepare),
        )
        .add_systems(
            Update,
            (
                views::sync_text_inputs,
                views::track_edits,
                leave::clear_entering,
                views::pass_presses_through,
            )
                .chain()
                .in_set(FynixSystems::PostMount),
        )
        // Navigation passes over hidden rows, and a popup built this
        // frame is hidden until its visibility propagates.
        .add_systems(
            PostUpdate,
            views::focus_initial_row
                .after(VisibilitySystems::VisibilityPropagate)
                .before(MenuFocusSystem)
                .before(InputFocusSystems::FocusChangeEvents),
        )
        .add_systems(
            PostUpdate,
            views::track_each_edit.before(EditableTextSystems),
        )
        .add_systems(Update, views::despawn_orphans);
    }
}

/// Builds `view` at the root of the UI, with no rules in force. Its
/// root is a [`TabGroup`], unless the view made it one already.
pub fn mount<T: Send + Sync + 'static>(
    world: &mut World,
    view: impl View<Bevy, T>,
) -> Entity {
    let root =
        world.resource_scope::<Mounts<T>, _>(|world, mut mounts| {
            world.resource_scope::<Theme<T>, _>(|world, theme| {
                let mut cx = Cx::new(world, &theme.0, &mut mounts.0);
                view.build(&mut cx)
            })
        });
    let mut entity = world.entity_mut(root);
    if !entity.contains::<TabGroup>() {
        entity.insert(TabGroup::default());
    }
    root
}

/// Builds `view` as a child of `parent`, for a view added while the
/// app runs, such as an atom of a text.
pub(crate) fn mount_under<T: Send + Sync + 'static>(
    world: &mut World,
    parent: Entity,
    view: impl View<Bevy, T>,
) -> Entity {
    world.resource_scope::<Mounts<T>, _>(|world, mut mounts| {
        world.resource_scope::<Theme<T>, _>(|world, theme| {
            let mut cx = Cx::new(world, &theme.0, &mut mounts.0);
            cx.under(parent, |cx| view.build(cx))
        })
    })
}
