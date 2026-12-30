#![doc = include_str!("../README.md")]
#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use core::marker::PhantomData;

use fynix::{Backend, Condition, Cx, View};

/// A backend whose nodes can be hovered, pressed, focused and
/// activated, and can say what they are to assistive technology.
pub trait Interactive: Backend + Sized {
    /// Holds while the pointer is over a node or one under it.
    type Hovered: Condition<Self>;
    /// Holds while a pointer button is down on a node.
    type Pressed: Condition<Self>;
    /// Holds while a node or one under it has input focus.
    type Focused: Condition<Self>;

    /// Runs `action` whenever `node` is activated: clicked, or
    /// pressed with a key while it has focus. Every action given to
    /// a node runs, in the order given.
    fn on_activate(
        world: &mut Self::World,
        node: Self::Node,
        action: Action<Self>,
    );

    /// Tells assistive technology what `node` is. A part of
    /// `semantics` left out stays as it was.
    fn describe(
        world: &mut Self::World,
        node: Self::Node,
        semantics: Semantics,
    );
}

/// What runs with the world when a node is activated.
pub type Action<B> =
    Box<dyn Fn(&mut <B as Backend>::World) + Send + Sync>;

/// What a node is to assistive technology.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Semantics {
    pub role: Option<Role>,
    /// What it is called, when its role and content do not say.
    pub label: Option<String>,
}

/// The kind of thing a node is to assistive technology.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Button,
    CheckBox,
    RadioButton,
    /// A set of [`RadioButton`](Self::RadioButton)s, one of them on.
    RadioGroup,
    Switch,
    Slider,
    /// A field for a number.
    SpinButton,
    TextInput,
    ComboBox,
    Label,
    Heading,
    Image,
    List,
    ListItem,
    Tree,
    TreeItem,
    Table,
    Row,
    Cell,
    Menu,
    MenuItem,
    TabList,
    Tab,
    TabPanel,
    Toolbar,
    /// What shows and hides what is under it.
    DisclosureTriangle,
    Dialog,
    Tooltip,
    /// A text that says how things are.
    Status,
    ProgressIndicator,
    Group,
}

#[cfg(feature = "accesskit")]
impl From<Role> for accesskit::Role {
    fn from(role: Role) -> Self {
        match role {
            Role::Button => Self::Button,
            Role::CheckBox => Self::CheckBox,
            Role::RadioButton => Self::RadioButton,
            Role::RadioGroup => Self::RadioGroup,
            Role::Switch => Self::Switch,
            Role::Slider => Self::Slider,
            Role::SpinButton => Self::SpinButton,
            Role::TextInput => Self::TextInput,
            Role::ComboBox => Self::ComboBox,
            Role::Label => Self::Label,
            Role::Heading => Self::Heading,
            Role::Image => Self::Image,
            Role::List => Self::List,
            Role::ListItem => Self::ListItem,
            Role::Tree => Self::Tree,
            Role::TreeItem => Self::TreeItem,
            Role::Table => Self::Table,
            Role::Row => Self::Row,
            Role::Cell => Self::Cell,
            Role::Menu => Self::Menu,
            Role::MenuItem => Self::MenuItem,
            Role::TabList => Self::TabList,
            Role::Tab => Self::Tab,
            Role::TabPanel => Self::TabPanel,
            Role::Toolbar => Self::Toolbar,
            Role::DisclosureTriangle => Self::DisclosureTriangle,
            Role::Dialog => Self::Dialog,
            Role::Tooltip => Self::Tooltip,
            Role::Status => Self::Status,
            Role::ProgressIndicator => Self::ProgressIndicator,
            Role::Group => Self::Group,
        }
    }
}

/// The state of a node the pointer is over, on any [`Interactive`]
/// backend: `.when_in::<Hovered, _>(..)`.
pub struct Hovered;

/// The state of a node a pointer button is down on, on any
/// [`Interactive`] backend.
pub struct Pressed;

/// The state of a node that has input focus, or holds the node that
/// does, on any [`Interactive`] backend.
pub struct Focused;

impl<B: Interactive> Condition<B> for Hovered {
    fn holds(world: &B::World, node: B::Node) -> bool {
        B::Hovered::holds(world, node)
    }

    fn watch(world: &mut B::World, node: B::Node) {
        B::Hovered::watch(world, node);
    }
}

impl<B: Interactive> Condition<B> for Pressed {
    fn holds(world: &B::World, node: B::Node) -> bool {
        B::Pressed::holds(world, node)
    }

    fn watch(world: &mut B::World, node: B::Node) {
        B::Pressed::watch(world, node);
    }
}

impl<B: Interactive> Condition<B> for Focused {
    fn holds(world: &B::World, node: B::Node) -> bool {
        B::Focused::holds(world, node)
    }

    fn watch(world: &mut B::World, node: B::Node) {
        B::Focused::watch(world, node);
    }
}

/// A view whose root node runs an action when activated.
pub struct OnActivate<V, F, T> {
    view: V,
    action: F,
    theme: PhantomData<fn() -> T>,
}

/// A view whose root node says what it is to assistive technology.
pub struct Described<V, T> {
    view: V,
    semantics: Semantics,
    theme: PhantomData<fn() -> T>,
}

impl<B, T, V, F> View<B, T> for OnActivate<V, F, T>
where
    B: Interactive,
    V: View<B, T>,
    F: Fn(&mut B::World) + Send + Sync + 'static,
{
    fn build(self, cx: &mut Cx<'_, B, T>) -> B::Node {
        let node = self.view.build(cx);
        B::on_activate(cx.world, node, Box::new(self.action));
        node
    }
}

impl<B, T, V> View<B, T> for Described<V, T>
where
    B: Interactive,
    V: View<B, T>,
{
    fn build(self, cx: &mut Cx<'_, B, T>) -> B::Node {
        let node = self.view.build(cx);
        B::describe(cx.world, node, self.semantics);
        node
    }
}

/// What any view of an [`Interactive`] backend can be made to answer
/// and say with.
pub trait InteractExt<B: Interactive, T>: View<B, T> + Sized {
    /// This view, running `action` with the world when its root node
    /// is activated.
    fn on_activate<F>(self, action: F) -> OnActivate<Self, F, T>
    where
        F: Fn(&mut B::World) + Send + Sync + 'static,
    {
        OnActivate {
            view: self,
            action,
            theme: PhantomData,
        }
    }

    /// This view, its root node said to assistive technology to be a
    /// `role`.
    fn accessible(self, role: Role) -> Described<Self, T> {
        Described {
            view: self,
            semantics: Semantics {
                role: Some(role),
                label: None,
            },
            theme: PhantomData,
        }
    }

    /// This view, its root node said to assistive technology to be a
    /// `role` called `label`.
    fn described(
        self,
        role: Role,
        label: impl Into<String>,
    ) -> Described<Self, T> {
        Described {
            view: self,
            semantics: Semantics {
                role: Some(role),
                label: Some(label.into()),
            },
            theme: PhantomData,
        }
    }
}

impl<B: Interactive, T, V: View<B, T>> InteractExt<B, T> for V {}
