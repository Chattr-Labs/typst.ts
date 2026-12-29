// Modified by Chattr Labs (2026): keeps the last two compiled documents and worlds, and adds jump_from_click and locate. See CHATTR.md.

use std::sync::Arc;

use reflexo_typst::{BrowserCompilerFeat, TypstDocument, TypstPagedDocument, WorldComputeGraph};
use reflexo_typst2vec::incr::IncrDocServer;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct IncrServer {
    inner: IncrDocServer,
    /// The last compile's document and world, for `jump_from_click`.
    last: Option<Compiled>,
    /// The one before, for a click measured on a preview that hasn't drawn
    /// the last one yet.
    previous: Option<Compiled>,
}

type Compiled = (Arc<TypstPagedDocument>, Arc<WorldComputeGraph<BrowserCompilerFeat>>);

impl Default for IncrServer {
    fn default() -> Self {
        let mut this = Self {
            inner: IncrDocServer::default(),
            last: None,
            previous: None,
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

        self.previous = self.last.replace((doc.clone(), graph));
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
        self.previous = None;
    }

    /// Where a click at (`x`, `y`) points on page `page` (0-based) of the
    /// last compiled document leads, or of the one before it if `previous`;
    /// see `jump::jump`.
    pub fn jump_from_click(&self, page: u32, x: f64, y: f64, previous: Option<bool>) -> Result<JsValue, JsValue> {
        let compiled = if previous.unwrap_or(false) { &self.previous } else { &self.last };
        let Some((doc, graph)) = compiled else {
            return Ok(JsValue::UNDEFINED);
        };
        crate::jump::jump(&graph.snap.world, doc, page as usize, x, y)
    }

    /// Where what is written at `offset` (UTF-16 code units) of the project
    /// file `path` is printed in the last compiled document, or in the one
    /// before it if `previous`; see `jump::locate`.
    pub fn locate(&self, path: &str, offset: u32, previous: Option<bool>) -> Result<JsValue, JsValue> {
        let compiled = if previous.unwrap_or(false) { &self.previous } else { &self.last };
        let Some((doc, graph)) = compiled else {
            return Ok(js_sys::Array::new().into());
        };
        crate::jump::locate(&graph.snap.world, doc, path, offset as usize)
    }
}
