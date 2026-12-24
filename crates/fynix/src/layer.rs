//! State rules as they apply to one element: props swapped in over
//! its own while a state holds, and swapped out when it stops.

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::backend::Backend;
use crate::mounted::Tick;
use crate::rules::When;
use crate::transition::Curve;
use crate::view::{Element, Layered};
use crate::visual::Visual;

/// The props a state rule sets on an element, and the state they
/// depend on.
pub(crate) struct Layer<B: Backend, E> {
    /// Built by the rule from an unset view, so only the props it
    /// writes are set.
    pub view: E,
    pub when: When<B>,
    /// The node the state is read on. `None` is the element's own.
    pub state_node: Option<B::Node>,
    /// Whether the rule was written on the element itself, so it
    /// overrides the call site. One written on an ancestor only
    /// sets what the call site left unset.
    pub own: bool,
}

impl<B: Backend, E> Layer<B, E> {
    /// The node the state is read on, for an element on `node`.
    pub fn state_node(&self, node: B::Node) -> B::Node {
        self.state_node.unwrap_or(node)
    }
}

impl<B: Backend, E: Layered> Layer<B, E> {
    /// The bits of the props to swap in for an element on `node`
    /// whose call site set `call_mask`, or `None` while the state
    /// does not hold.
    fn mask(
        &self,
        world: &B::World,
        node: B::Node,
        call_mask: u64,
    ) -> Option<u64> {
        let holds = (self.when.holds)(world, self.state_node(node));
        let allowed = if self.own { u64::MAX } else { !call_mask };
        holds.then(|| self.view.set_mask() & allowed)
    }
}

/// What a mounted element stores alongside its props.
pub(crate) struct Live<B: Backend, E> {
    /// Weakest first.
    pub layers: Box<[Layer<B, E>]>,
    /// The props the call site set.
    pub call_mask: u64,
    /// Layers from rules for every kind of element, weakest first.
    pub visual_layers: Box<[Layer<B, Visual<B::World>>]>,
    /// The [`Visual`] props the call site set.
    pub visual_call_mask: u64,
    /// The curve its props animate over, if a transition rule
    /// applies to it.
    pub transition: Option<Curve>,
}

impl<B: Backend, E> Live<B, E> {
    /// Whether any state rule applies to the element.
    pub fn is_layered(&self) -> bool {
        !self.layers.is_empty() || !self.visual_layers.is_empty()
    }

    /// Makes the backend report every node a state rule is read on.
    pub fn watch(&self, world: &mut B::World, node: B::Node) {
        let whens = self
            .layers
            .iter()
            .map(|layer| (layer.when, layer.state_node));
        let visual = self
            .visual_layers
            .iter()
            .map(|layer| (layer.when, layer.state_node));
        for (when, on) in whens.chain(visual) {
            (when.watch)(world, on.unwrap_or(node));
        }
    }

    /// The nodes other than the element's own that its state rules
    /// are read on.
    pub fn other_state_nodes(
        &self,
        node: B::Node,
    ) -> impl Iterator<Item = B::Node> {
        let ons = self.layers.iter().map(|layer| layer.state_node);
        let visual =
            self.visual_layers.iter().map(|layer| layer.state_node);
        ons.chain(visual).flatten().filter(move |&on| on != node)
    }

    /// Updates the props of `element` in `dirty` with every layer
    /// whose state holds swapped in, each layer swapped out again
    /// after. Layers for every kind of element go first, so the
    /// element's own kind takes precedence. Returns whether a prop is
    /// still animating.
    #[allow(clippy::too_many_arguments)]
    pub fn update<T>(
        &mut self,
        element: &mut E,
        slots: &mut E::Slots,
        dirty: u64,
        world: &mut B::World,
        node: B::Node,
        theme: &T,
        tick: Tick,
    ) -> bool
    where
        E: Element<B, T>,
    {
        let mut visual_swapped = Vec::new();
        for (index, layer) in
            self.visual_layers.iter_mut().enumerate()
        {
            let Some(mask) =
                layer.mask(world, node, self.visual_call_mask)
            else {
                continue;
            };
            if let Some(mut visual) = element.visual() {
                visual.swap_props(&mut layer.view, mask);
                visual_swapped.push((index, mask));
            }
        }
        let mut swapped = Vec::new();
        for (index, layer) in self.layers.iter_mut().enumerate() {
            let Some(mask) = layer.mask(world, node, self.call_mask)
            else {
                continue;
            };
            element.swap_props(&mut layer.view, mask);
            swapped.push((index, mask));
        }

        let animating = element.update(
            slots,
            dirty,
            world,
            node,
            theme,
            tick,
            self.transition,
        );

        for (index, mask) in swapped.into_iter().rev() {
            element.swap_props(&mut self.layers[index].view, mask);
        }
        for (index, mask) in visual_swapped.into_iter().rev() {
            if let Some(mut visual) = element.visual() {
                visual.swap_props(
                    &mut self.visual_layers[index].view,
                    mask,
                );
            }
        }
        animating
    }

    /// The bits of the props a bound prop in any layer may have
    /// changed. Every check runs, as each tracks its own last state.
    pub fn changed<T>(&mut self, world: &B::World) -> u64
    where
        E: Element<B, T>,
    {
        let own = self.layers.iter_mut().fold(0, |changed, layer| {
            layer.view.changed(world) | changed
        });
        let bits = E::visual_bits();
        self.visual_layers.iter_mut().fold(own, |changed, layer| {
            layer.view.changed_bits(world, bits) | changed
        })
    }

    /// The bits of every prop a state rule can change.
    pub fn layered<T>(&self) -> u64
    where
        E: Element<B, T>,
    {
        let own = self
            .layers
            .iter()
            .fold(0, |mask, layer| layer.view.set_mask() | mask);
        let [opacity, scale] = E::visual_bits();
        self.visual_layers.iter().fold(own, |mask, layer| {
            let set = layer.view.set_mask();
            let opacity = if set & 1 != 0 { opacity } else { 0 };
            let scale = if set & 2 != 0 { scale } else { 0 };
            mask | opacity | scale
        })
    }
}
