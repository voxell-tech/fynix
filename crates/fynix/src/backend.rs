//! What views are built into.

use core::any::TypeId;
use core::hash::Hash;

/// A world of nodes. Views above the elements are generic over it;
/// each element is written once per backend.
pub trait Backend: 'static {
    type World: 'static;
    type Node: Copy + Eq + Hash + Send + Sync + 'static;

    /// A new, empty node under `parent`, or at the root, for the
    /// element whose type is `kind`. `None` for a node no element is
    /// written on, such as a composite's root.
    fn spawn(
        world: &mut Self::World,
        parent: Option<Self::Node>,
        kind: Option<TypeId>,
    ) -> Self::Node;

    /// Removes `node` and every node under it.
    fn despawn(world: &mut Self::World, node: Self::Node);

    /// Whether `node` is still in the world. A structural view whose
    /// container is despawned is dropped instead of rebuilt.
    fn is_spawned(_world: &Self::World, _node: Self::Node) -> bool {
        true
    }

    /// Sets the order of the children of `parent`, which `children`
    /// lists whole.
    fn reorder(
        world: &mut Self::World,
        parent: Self::Node,
        children: &[Self::Node],
    );

    /// A hook run when an element is mounted on `node`, for calling
    /// [`Mounted::unmount`](crate::Mounted::unmount) once it is despawned.
    fn on_mount(_world: &mut Self::World, _node: Self::Node) {}

    /// Sets `node` to its leaving state: the root of a view a
    /// structural view has dropped, retained while it animates out.
    /// It should stop receiving input.
    fn leave(_world: &mut Self::World, _node: Self::Node) {}

    /// Excludes `node`, the root of a view a structural view has just
    /// built, from the layout and hides it, with its natural
    /// size measurable once a layout has run, and stops it receiving
    /// input. It is held until [`collapse`](Self::collapse) is first
    /// called on it, and released by [`release`](Self::release).
    fn hold(_world: &mut Self::World, _node: Self::Node) {}

    /// Sets the space `node` occupies in its parent's layout,
    /// `progress` of the way from its natural size to nothing. The
    /// first call measures the natural size, and adds a held node to
    /// the layout. A leaving view is called with 0 first and 1 last,
    /// then despawned. An entering one is called with 1 first and 0
    /// last, then released.
    fn collapse(
        _world: &mut Self::World,
        _node: Self::Node,
        _progress: f32,
    ) {
    }

    /// Restores `node` after [`hold`](Self::hold): in the
    /// layout as it was built, receiving input, and no longer
    /// entering, so what it animates in from starts to move. Without
    /// a `collapse` before it, as under reduced motion, it was never
    /// in the layout.
    fn release(_world: &mut Self::World, _node: Self::Node) {}
}
