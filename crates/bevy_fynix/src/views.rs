//! The views this crate ships.

mod atom;
pub(crate) mod behavior;
mod button;
mod checkbox;
mod context_menu;
mod divider;
mod dropdown;
mod field;
mod field_row;
mod foldable;
mod frame;
mod history;
mod icon;
mod label;
mod menu;
mod number_field;
mod one_line;
mod overlay;
mod popup;
pub(crate) mod rich;
mod rich_field;
mod segmented;
mod slider;
mod stack;
mod text_input;
mod tooltip;
mod virtual_list;

pub use atom::Atom;
pub(crate) use atom::plugin as atom_plugin;
pub(crate) use behavior::activated;
pub use behavior::{
    BehaviorExt, Identified, OnActivateWith, SpawnedWith, Tagged,
    Toned,
};
pub(crate) use button::plugin as button_plugin;
pub use button::{
    Button, TintedIcon, button, danger, ghost, icon_button, menu_bar,
    primary, segment, tint, tint_to, tinted_icon,
};
pub use checkbox::{Checkbox, checkbox};
pub(crate) use context_menu::dismiss as dismiss_context_menu;
pub use context_menu::{
    ContextMenu, ContextMenuExt, open_context_menu,
};
pub use divider::{Axis, Divider, divider, revealed};
pub use dropdown::{
    Dropdown, MenuEntry, MenuTitle, dropdown, menu_button,
};
pub(crate) use dropdown::{
    ListWidth, Parts, close, describe_opener, list,
    on_menu_event as toggle_dropdown,
};
pub use field::{TextField, text_field};
pub use field_row::{AnimatedField, FieldRow, HasAction, field_row};
pub use foldable::{Foldable, Open, foldable};
pub use frame::{Frame, FrameProps, frame};
pub use icon::{Icon, IconProps, icon};
pub use label::{Label, LabelProps, label};
pub use menu::{
    MENU_Z, MenuItem, Submenu, TOOLTIP_Z, menu_item, menu_surface,
    submenu,
};
pub(crate) use menu::{
    close_on_escape, close_on_outside_press, despawn_orphans,
    focus_initial_row,
};
pub(crate) use number_field::Unit;
pub use number_field::{Number, NumberField, number_field};
pub(crate) use one_line::plugin as one_line_plugin;
pub use one_line::{OneLine, one_line};
pub use popup::{
    DISMISS, POPUP, Popup, PopupBackdrop, corners, popup,
};
pub(crate) use popup::{open_order, plugin as popup_plugin};
pub use rich::{
    ItalicFaces, LineColor, Rich, RichAtoms, RichProps, Span,
    SpanStyle, Spans, rich,
};
pub(crate) use rich_field::plugin as rich_field_plugin;
pub use rich_field::{
    Caret, Enter, Mark, MarkKind, Piece, Plain, PlainAtom, RichField,
    RichFieldView, rich_field,
};
pub use segmented::{Segmented, segmented};
pub use slider::{Slider, slider};
pub use stack::{
    RootComponents, Stack, column, overlay, row, scroll,
};
pub use text_input::{TextHistory, TextInput, TextInputProps};
pub(crate) use text_input::{
    sync_text_inputs, track_each_edit, track_edits,
};
pub use tooltip::{Tooltip, TooltipExt, TooltipTiming};
pub(crate) use tooltip::{
    pass_presses_through, press_source, tick as tick_tooltips,
};
pub(crate) use virtual_list::plugin as virtual_list_plugin;
pub use virtual_list::{
    RowSlot, RowSpan, VirtualList, VirtualListView, virtual_list,
};
