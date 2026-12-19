// Modified by Chattr Labs (2026): keeps the last compiled document and world, and adds jump_from_click. See CHATTR.md.

use std::sync::Arc;

use reflexo_typst::{BrowserCompilerFeat, TypstDocument, TypstPagedDocument, WorldComputeGraph};
use reflexo_typst2vec::incr::IncrDocServer;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct IncrServer {
    inner: IncrDocServer,
    /// The last compile's document and world, for `jump_from_click`.
    last: Option<(Arc<TypstPagedDocument>, Arc<WorldComputeGraph<BrowserCompilerFeat>>)>,
}

impl Default for IncrServer {
    fn default() -> Self {
        let mut this = Self {
            inner: IncrDocServer::default(),
            last: None,
        };
        this.inner.set_should_attach_debug_info(true);
        this
    }
}

impl IncrServer {
    pub(crate) fn update(
        &mut self,
        doc: Arc<TypstPagedDocument>,
        graph: Arc<WorldComputeGraph<BrowserCompilerFeat>>,
    ) -> Vec<u8> {
        // evicted by compiler
        // comemo::evict(30);

        self.last = Some((doc.clone(), graph));
        self.inner.pack_delta(&TypstDocument::Paged(doc))
    }
}

#[wasm_bindgen]
impl IncrServer {
    pub fn set_attach_debug_info(&mut self, attach: bool) {
        self.inner.set_should_attach_debug_info(attach);
    }

    pub fn current(&mut self) -> Option<Vec<u8>> {
        self.inner.pack_current()
    }

    pub fn reset(&mut self) {
        self.inner = IncrDocServer::default();
        self.last = None;
    }

    /// Where a click at (`x`, `y`) points on page `page` (0-based) of the
    /// last compiled document leads; see `jump::jump`.
    pub fn jump_from_click(&self, page: u32, x: f64, y: f64) -> Result<JsValue, JsValue> {
        let Some((doc, graph)) = &self.last else {
            return Ok(JsValue::UNDEFINED);
        };
        crate::jump::jump(&graph.snap.world, doc, page as usize, x, y)
    }

}
