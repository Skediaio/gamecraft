//! The identity of a layer a host draws by its revision.

use std::sync::Arc;

/// Which layer a revision counts the changes of: a token a host compares beside the
/// revision of a layer it draws (the water's, [`crate::Runoff::revision`]; the ruts',
/// [`crate::Ruts::revision`]), because another layer (a game begun again, another world, a
/// save loaded, a simulation put back) may stand at the very number with other cells in it.
///
/// A layer made anew has its own, and so has every copy of a layer: a copy goes its own way
/// from the same number. Only [`LayerOrigin::shared`], which what a host reads of a layer is
/// given, is the same token. It is no part of the layer's state: any two compare equal, and nothing of
/// it reaches the state hash.
#[derive(Debug, Default)]
pub struct LayerOrigin(Arc<()>);

impl LayerOrigin {
    /// The same token once more: for what is read from the layer as it stands.
    pub fn shared(&self) -> LayerOrigin {
        LayerOrigin(Arc::clone(&self.0))
    }

    /// Whether `other` is this token: the two were read from one layer, and no copy of it.
    pub fn is(&self, other: &LayerOrigin) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Clone for LayerOrigin {
    /// Another token: the copy of a layer is another layer from here on.
    fn clone(&self) -> LayerOrigin {
        LayerOrigin::default()
    }
}

impl PartialEq for LayerOrigin {
    /// Always equal: the token is not state.
    fn eq(&self, _: &LayerOrigin) -> bool {
        true
    }
}
