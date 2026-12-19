// Added by Chattr Labs (2026), under the Apache License 2.0 like the rest of
// this repository. See CHATTR.md.

//! Click-to-source for the preview: Typst's own `jump_from_click`, run on the
//! document and world of the incremental server's last compile.

use typst::diag::FileResult;
use typst::foundations::{Bytes, Datetime};
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::visualize::FillRule;
use typst::syntax::{FileId, Source, Span, SyntaxKind};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, World};
use reflexo_typst::TypstPagedDocument;
use typst_ide::{IdeWorld, Jump};
use wasm_bindgen::prelude::*;

/// Lends a world to typst-ide, which wants its own trait.
pub(crate) struct IdeView<'a>(pub &'a dyn World);

impl World for IdeView<'_> {
    fn library(&self) -> &LazyHash<Library> {
        self.0.library()
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.0.book()
    }
    fn main(&self) -> FileId {
        self.0.main()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.0.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.0.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.0.font(index)
    }
    fn today(&self, offset: Option<i64>) -> Option<Datetime> {
        self.0.today(offset)
    }
}

impl IdeWorld for IdeView<'_> {
    fn upcast(&self) -> &dyn World {
        self
    }
}

fn set(obj: &js_sys::Object, key: &str, value: JsValue) -> Result<(), JsValue> {
    js_sys::Reflect::set(obj, &key.into(), &value)?;
    Ok(())
}

/// Whether a file is the project's own: those are in a "ws" (workspace)
/// package; real packages (`@preview/...`) are not.
fn in_project(id: FileId) -> bool {
    id.package().map_or(true, |p| p.namespace == "ws")
}

/// `{ path, offset }` for a byte offset in a file, `offset` in UTF-16 code units.
fn file_place(world: &dyn World, id: FileId, offset: usize) -> Result<JsValue, JsValue> {
    let source = world.source(id).map_err(|e| JsValue::from(format!("{e:?}")))?;
    let utf16 = source.lines().byte_to_utf16(offset).unwrap_or(offset);
    let out = js_sys::Object::new();
    let path = id.vpath().as_rooted_path().to_string_lossy().to_string();
    set(&out, "path", path.into())?;
    set(&out, "offset", (utf16 as f64).into())?;
    Ok(out.into())
}

/// Where a click at (`x`, `y`) points on page `page` (0-based) leads:
///
/// - `{ path, offset }`: a place in one of the project's files, `offset` in
///   UTF-16 code units (as JavaScript strings count), `path` rooted ("/main.typ")
/// - `{ text, index, near? }`: text with no place in the project (a string a
///   template styled, such as a title or an author's name, which Typst gives
///   no span; or text a package wrote), with the clicked character's UTF-16
///   index in it, for the page to find in the source itself; `near` is
///   `{ path, offset }` for the nearest of the project's own text on the same
///   line, for when it can't (a label such as "Abstract", a heading's
///   number); `others` the line's other text with no place (nearest first),
///   to look for when there is no `near` ("Index Terms—Typst, Previews")
/// - `{ url }`: an external link
/// - `{ page, x, y }`: a place in the document (an internal link), 0-based page
/// - `undefined`: nothing there
///
/// Text under the click comes first, so a click on a citation or a reference
/// (which are links too) goes to it in the source, not to what it links to.
/// Shapes, images and links come from `typst_ide::jump_from_click`.
pub(crate) fn jump(
    world: &dyn World,
    doc: &TypstPagedDocument,
    page: usize,
    x: f64,
    y: f64,
) -> Result<JsValue, JsValue> {
    let Some(page) = doc.pages.get(page) else {
        return Ok(JsValue::UNDEFINED);
    };
    let click = Point::new(Abs::pt(x), Abs::pt(y));
    let out = js_sys::Object::new();
    // Text under the click; else a shape, an image or a link; else the
    // nearest text, for a click beside a line, between lines or between a
    // table's cells.
    // Text under the click, else text near it (beside a line, between
    // lines, between a table's cells), else a shape, an image or a link.
    // Text near the click comes before shapes: a page or a block with a
    // background is a shape under everything.
    let hit = glyph_at(&page.frame, Transform::identity(), click).or_else(|| {
        nearest_glyph(&page.frame, click)
            .and_then(|near| glyph_at(&page.frame, Transform::identity(), near))
    });
    let jump = if hit.is_none() {
        typst_ide::jump_from_click(&IdeView(world), doc, &page.frame, click)
    } else {
        None
    };
    let jump = match hit {
        Some(hit) => match text_jump(world, &hit) {
            Some(Jump::File(id, offset)) if in_project(id) => Some(Jump::File(id, offset)),
            // Text with no place in the project: a string a template styled,
            // or text a package wrote (a label such as "Abstract", a
            // heading's number, an author's e-mail printed by the template).
            _ => {
                set(&out, "text", hit.text.as_str().into())?;
                set(&out, "index", (hit.index as f64).into())?;
                let (near, others) = on_line(world, &page.frame, hit.baseline, click.x, &hit.text);
                if let Some((id, offset)) = near {
                    set(&out, "near", file_place(world, id, offset)?)?;
                }
                let list = js_sys::Array::new();
                for text in others {
                    list.push(&text.into());
                }
                set(&out, "others", list.into())?;
                return Ok(out.into());
            }
        },
        None => jump,
    };
    let Some(jump) = jump else {
        return Ok(JsValue::UNDEFINED);
    };
    match jump {
        Jump::File(id, offset) if in_project(id) => {
            return file_place(world, id, offset);
        }
        // A shape or an image a package drew.
        Jump::File(..) => return Ok(JsValue::UNDEFINED),
        Jump::Url(url) => set(&out, "url", url.as_str().into())?,
        Jump::Position(pos) => {
            set(&out, "page", ((pos.page.get() - 1) as f64).into())?;
            set(&out, "x", pos.point.x.to_pt().into())?;
            set(&out, "y", pos.point.y.to_pt().into())?;
        }
    }
    Ok(out.into())
}

/// A glyph under a click: its span, and its run's text with the click's
/// place in it (before the glyph, or after it on its right half), both in
/// bytes and in UTF-16 code units.
struct GlyphHit {
    span: Span,
    span_offset: u16,
    after: bool,
    glyph_len: usize,
    text: String,
    index: usize,
    /// The glyph's baseline on the page, in points.
    baseline: f64,
}

/// The glyph under `click`, found the way `typst_ide::jump_from_click` finds
/// one (topmost first, through groups' clips and transforms). `ts` takes the
/// frame's coordinates to the page's.
fn glyph_at(frame: &Frame, ts: Transform, click: Point) -> Option<GlyphHit> {
    for &(mut pos, ref item) in frame.items().rev() {
        match item {
            FrameItem::Group(group) => {
                let inner = ts.pre_concat(Transform::translate(pos.x, pos.y)).pre_concat(group.transform);
                let pos = click - pos;
                if let Some(clip) = &group.clip {
                    if !clip.contains(FillRule::NonZero, pos) {
                        continue;
                    }
                }
                let Some(inv) = group.transform.invert() else { continue };
                if let Some(hit) = glyph_at(&group.frame, inner, pos.transform_inf(inv)) {
                    return Some(hit);
                }
            }
            FrameItem::Text(text) => {
                for glyph in &text.glyphs {
                    let width = glyph.x_advance.at(text.size);
                    let top = pos.y - text.size;
                    let bottom = pos.y + text.size * DESCENT;
                    if click.x >= pos.x && click.x <= pos.x + width && click.y >= top && click.y <= bottom {
                        let after = (click.x - pos.x) > width / 2.0;
                        let range = glyph.range();
                        let s = text.text.as_str();
                        let byte = (if after { range.end } else { range.start }).min(s.len());
                        let index = s.get(..byte).map_or(0, |p| p.encode_utf16().count());
                        let (span, span_offset) = glyph.span;
                        return Some(GlyphHit {
                            span,
                            span_offset,
                            after,
                            glyph_len: range.len(),
                            text: s.to_string(),
                            index,
                            baseline: Point::new(pos.x, pos.y).transform(ts).y.to_pt(),
                        });
                    }
                    pos.x += width;
                }
            }
            _ => {}
        }
    }
    None
}

/// Where a glyph with a span comes from, as `typst_ide::jump_from_click`
/// works it out: the character itself in text and math, else the start of
/// the syntax node that made it.
fn text_jump(world: &dyn World, hit: &GlyphHit) -> Option<Jump> {
    let (id, offset) = glyph_source(world, hit.span, hit.span_offset, hit.after, hit.glyph_len)?;
    Some(Jump::File(id, offset))
}

/// The file and byte offset a glyph's span leads to (after the glyph if
/// `after`).
fn glyph_source(
    world: &dyn World,
    span: Span,
    span_offset: u16,
    after: bool,
    glyph_len: usize,
) -> Option<(FileId, usize)> {
    let id = span.id()?;
    let source = world.source(id).ok()?;
    let node = source.find(span)?;
    let offset = if matches!(node.kind(), SyntaxKind::Text | SyntaxKind::MathText) {
        let range = node.range();
        let mut offset = range.start + usize::from(span_offset);
        if after {
            offset += glyph_len;
        }
        offset.min(range.end)
    } else {
        node.offset()
    };
    Some((source.id(), offset))
}

/// On the line with baseline `baseline` (page points): the place of the
/// project's own text nearest `x` (before its nearest glyph, or after it if
/// the glyph is left of `x`), and the line's other runs of text with no place
/// in the project, nearest first, `clicked` (the run clicked) left out.
fn on_line(
    world: &dyn World,
    frame: &Frame,
    baseline: f64,
    x: Abs,
    clicked: &str,
) -> (Option<(FileId, usize)>, Vec<String>) {
    let mut best: Option<(f64, (FileId, usize))> = None;
    let mut others: Vec<(f64, String)> = Vec::new();
    line_in(world, frame, Transform::identity(), baseline, x.to_pt(), &mut best, &mut others);
    others.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut texts: Vec<String> = Vec::new();
    for (_, text) in others {
        if text != clicked && !texts.contains(&text) {
            texts.push(text);
        }
    }
    (best.map(|(_, place)| place), texts)
}

fn line_in(
    world: &dyn World,
    frame: &Frame,
    ts: Transform,
    baseline: f64,
    x: f64,
    best: &mut Option<(f64, (FileId, usize))>,
    others: &mut Vec<(f64, String)>,
) {
    for &(pos, ref item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let ts = ts.pre_concat(Transform::translate(pos.x, pos.y)).pre_concat(group.transform);
                line_in(world, &group.frame, ts, baseline, x, best, others);
            }
            FrameItem::Text(text) => {
                if (Point::new(pos.x, pos.y).transform(ts).y.to_pt() - baseline).abs() > 1.0 {
                    continue;
                }
                let mut gx = pos.x;
                let mut placed = false;
                let mut nearest = f64::MAX;
                for glyph in &text.glyphs {
                    let width = glyph.x_advance.at(text.size);
                    let middle = Point::new(gx + width / 2.0, pos.y).transform(ts).x.to_pt();
                    gx += width;
                    let distance = (middle - x).abs();
                    nearest = nearest.min(distance);
                    let (span, span_offset) = glyph.span;
                    if span.is_detached() {
                        continue;
                    }
                    let after = middle < x;
                    match glyph_source(world, span, span_offset, after, glyph.range().len()) {
                        Some((id, offset)) if in_project(id) => {
                            placed = true;
                            if best.as_ref().map_or(true, |(d, _)| distance < *d) {
                                *best = Some((distance, (id, offset)));
                            }
                        }
                        _ => {}
                    }
                }
                if !placed && !text.text.trim().is_empty() {
                    others.push((nearest, text.text.to_string()));
                }
            }
            _ => {}
        }
    }
}

/// How far from text a click still counts as on it, in points; vertical
/// distance counts one and a half times, so a click beside a line goes to
/// that line rather than to the one above or below.
const NEAR: f64 = 24.0;

/// How far below the baseline a glyph's box reaches, as a share of the font
/// size: the descenders (g, p, y), and the gap under a line set tight.
/// (`typst_ide::jump_from_click` stops at the baseline.)
const DESCENT: f64 = 0.25;

/// A point on the glyph nearest `click` (within `NEAR`), on the side of its
/// middle the click is on, in the page's coordinates; or None.
fn nearest_glyph(frame: &Frame, click: Point) -> Option<Point> {
    let mut best: Option<(f64, Point)> = None;
    nearest_in(frame, Transform::identity(), click, &mut best);
    best.filter(|(d, _)| *d <= NEAR).map(|(_, p)| p)
}

/// `ts` takes the frame's coordinates to the page's.
fn nearest_in(frame: &Frame, ts: Transform, click: Point, best: &mut Option<(f64, Point)>) {
    for &(pos, ref item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let ts = ts.pre_concat(Transform::translate(pos.x, pos.y)).pre_concat(group.transform);
                nearest_in(&group.frame, ts, click, best);
            }
            FrameItem::Text(text) => {
                let mut x = pos.x;
                let top = pos.y - text.size;
                for glyph in &text.glyphs {
                    let width = glyph.x_advance.at(text.size);
                    let bottom = pos.y + text.size * DESCENT;
                    let corners = [
                        Point::new(x, top),
                        Point::new(x + width, top),
                        Point::new(x, bottom),
                        Point::new(x + width, bottom),
                    ]
                    .map(|p| p.transform(ts));
                    let (mut l, mut r, mut t, mut b) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
                    for c in corners {
                        l = l.min(c.x.to_pt());
                        r = r.max(c.x.to_pt());
                        t = t.min(c.y.to_pt());
                        b = b.max(c.y.to_pt());
                    }
                    let (cx, cy) = (click.x.to_pt(), click.y.to_pt());
                    let dx = if cx < l { l - cx } else if cx > r { cx - r } else { 0.0 };
                    let dy = if cy < t { t - cy } else if cy > b { cy - b } else { 0.0 };
                    let d = dx.hypot(dy * 1.5);
                    if best.map_or(true, |(bd, _)| d < bd) {
                        // A quarter of the way in from the side the click is on.
                        let fx = if cx < (l + r) / 2.0 { 0.25 } else { 0.75 };
                        let local = Point::new(x + width * fx, top + text.size * 0.5);
                        *best = Some((d, local.transform(ts)));
                    }
                    x += width;
                }
            }
            _ => {}
        }
    }
}
