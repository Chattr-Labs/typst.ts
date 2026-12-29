// Added by Chattr Labs (2026), under the Apache License 2.0 like the rest of
// this repository. See CHATTR.md.

//! Click-to-source for the preview: Typst's own `jump_from_click`, run on the
//! document and world of the incremental server's last compile. And the way
//! back, for a preview that follows the cursor: `locate`.

use typst::diag::FileResult;
use typst::foundations::{Bytes, Datetime};
use typst::layout::{Abs, Frame, FrameItem, Point, Size, Transform};
use typst::visualize::FillRule;
use typst::syntax::{ast, FileId, LinkedNode, Side, Source, Span, SyntaxKind};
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

/// Something printed that comes from the file the cursor is in.
struct Placed {
    /// The bytes of the source it comes from.
    start: usize,
    end: usize,
    /// Its place among the pages' items, in the order they are laid out.
    order: usize,
    /// Text or an image, rather than a shape (a border, a background).
    content: bool,
    spot: Spot,
}

/// A box on a page, in points.
#[derive(Clone, Copy, PartialEq)]
struct Spot {
    page: usize,
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// Where what is written at `offset` (UTF-16 code units) of the project file
/// `path` ("/main.typ") is printed: an array of `{ page, left, top, width,
/// height }`, the box of the run of text (or the image) in points on that
/// 0-based page. Empty if nothing near the cursor is printed.
///
/// `typst_ide::jump_from_cursor` only knows words and math letters, and
/// gives the start of their paragraph. This gives the line, for whatever the
/// compiler knows the source of, or for what is printed closest by in the
/// source: within the same paragraph or call, so that a `#set` line or a
/// helper function doesn't lead somewhere unrelated.
///
/// More than one box means the same source is printed several times (text
/// inside a function the paper calls repeatedly). A heading that is also in
/// the contents or a running header gives only the heading itself.
pub(crate) fn locate(
    world: &dyn World,
    doc: &TypstPagedDocument,
    path: &str,
    offset: usize,
) -> Result<JsValue, JsValue> {
    let out = js_sys::Array::new();
    for spot in spots(world, doc, path, offset) {
        let obj = js_sys::Object::new();
        set(&obj, "page", (spot.page as f64).into())?;
        set(&obj, "left", spot.left.into())?;
        set(&obj, "top", spot.top.into())?;
        set(&obj, "width", spot.width.into())?;
        set(&obj, "height", spot.height.into())?;
        out.push(&obj.into());
    }
    Ok(out.into())
}

fn spots(world: &dyn World, doc: &TypstPagedDocument, path: &str, offset: usize) -> Vec<Spot> {
    let id = world.main().join(path);
    let Ok(source) = world.source(id) else { return vec![] };
    let len = source.text().len();
    let cursor = source.lines().utf16_to_byte(offset).unwrap_or(len);

    let mut walk = Walk { source: &source, page: 0, order: 0, last: None, placed: vec![] };
    for (i, page) in doc.pages.iter().enumerate() {
        walk.page = i;
        walk.frame(&page.frame, Transform::identity());
    }
    let placed = walk.placed;

    let root = LinkedNode::new(source.root());
    let (from, to) = region(&root, cursor);
    // How far from the cursor, with what it touches first; of those, the
    // smallest piece of source (a letter, not the call around it); and of
    // the letters either side of the cursor, the one before it.
    let key = |p: &Placed| {
        let away = if cursor < p.start { p.start - cursor } else { cursor.saturating_sub(p.end) };
        (away, !p.content, p.end - p.start, p.start >= cursor)
    };
    let best = placed.iter().filter(|p| from < to && p.start < to && p.end > from).map(|p| (key(p), p.start, p.end)).min();

    // A string a template prints (a title, an author's name) has no place in
    // the source that the compiler knows, so it is found by its text.
    if best.map_or(true, |((away, ..), ..)| away > 0) {
        if let Some(text) = string_at(&root, cursor) {
            let mut found = None;
            for (i, page) in doc.pages.iter().enumerate() {
                unplaced_text(&page.frame, Transform::identity(), i, &text, &mut found);
            }
            if let Some((_, spot)) = found {
                return vec![spot];
            }
        }
    }

    let Some((_, start, end)) = best else { return vec![] };
    // Each time it is printed: its pieces that follow one another (the
    // letters and lines of what a call wrote).
    let mut printings: Vec<&[Placed]> = vec![];
    let mut i = 0;
    while i < placed.len() {
        let same = placed[i..].iter().take_while(|p| p.start == start && p.end == end).count();
        if same > 0 {
            printings.push(&placed[i..i + same]);
        }
        i += same.max(1);
    }
    if printings.len() > 1 {
        // Printed more than once. The text itself has more of the source
        // around it printed around it than a copy (in the contents, or a
        // running header) does. Text in a function called repeatedly has
        // about as much each time, and all of those are kept.
        let around = |pieces: &[Placed]| {
            let first = pieces[0].order;
            let last = first + pieces.len();
            placed[first.saturating_sub(AROUND)..(last + AROUND).min(placed.len())]
                .iter()
                .filter(|p| p.content && p.end + AROUND >= start && p.start <= end + AROUND)
                .count()
        };
        let counts: Vec<usize> = printings.iter().map(|pieces| around(pieces)).collect();
        let most = counts.iter().copied().max().unwrap_or(0);
        let mut counts = counts.into_iter();
        printings.retain(|_| counts.next().is_some_and(|n| n * 5 >= most * 4));
    }
    let mut out: Vec<Spot> = printings.into_iter().flatten().map(|p| p.spot).collect();
    out.dedup();
    out
}

/// How much around text is compared to tell it from its copies: bytes of
/// source, and letters on the page.
const AROUND: usize = 400;

/// The stretch of source in which something printed counts as being at the
/// cursor: the paragraph (up to the blank lines around it, or a `#set`,
/// `#show`, `#let` or `#import`), or, in one of those, only that. A comment
/// prints nothing.
fn region(root: &LinkedNode, cursor: usize) -> (usize, usize) {
    let leaf = root.leaf_at(cursor, Side::Before).or_else(|| root.leaf_at(cursor, Side::After));
    let statement = |kind: SyntaxKind| {
        matches!(
            kind,
            SyntaxKind::SetRule | SyntaxKind::ShowRule | SyntaxKind::LetBinding | SyntaxKind::ModuleImport
        )
    };
    if leaf.as_ref().is_some_and(|n| matches!(n.kind(), SyntaxKind::LineComment | SyntaxKind::BlockComment)) {
        return (cursor, cursor);
    }
    let mut node = leaf;
    let mut around = None;
    while let Some(n) = node {
        if statement(n.kind()) {
            return (n.range().start, n.range().end);
        }
        // The innermost markup with blank lines (or the like) in it: a paragraph of a
        // paper that is one big argument to a template.
        if around.is_none() && n.kind() == SyntaxKind::Markup {
            let (mut from, mut to, mut split) = (n.range().start, n.range().end, false);
            for child in n.children().filter(|c| c.kind() == SyntaxKind::Parbreak || statement(c.kind())) {
                split = true;
                let range = child.range();
                // On the blank lines: the paragraphs on both sides.
                if range.end <= cursor {
                    from = from.max(range.end);
                } else if range.start >= cursor {
                    to = to.min(range.start);
                }
            }
            if split || n.parent().is_none() {
                around = Some((from, to));
            }
        }
        node = n.parent().cloned();
    }
    around.unwrap_or((0, root.range().end))
}

/// The text of the string the cursor is in, if there is enough of it to
/// look for.
fn string_at(root: &LinkedNode, cursor: usize) -> Option<String> {
    [Side::Before, Side::After].into_iter().find_map(|side| {
        let leaf = root.leaf_at(cursor, side)?;
        let text = leaf.cast::<ast::Str>()?.get().trim().to_string();
        (text.chars().count() >= 4).then_some(text)
    })
}

/// The longest run of text without a source that is, or holds, or is part
/// of (one line of it) `wanted`.
fn unplaced_text(frame: &Frame, ts: Transform, page: usize, wanted: &str, best: &mut Option<(usize, Spot)>) {
    for &(pos, ref item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let ts = ts.pre_concat(Transform::translate(pos.x, pos.y)).pre_concat(group.transform);
                unplaced_text(&group.frame, ts, page, wanted, best);
            }
            FrameItem::Text(text) if text.glyphs.iter().all(|g| g.span.0.is_detached()) => {
                let run = text.text.trim();
                let shared = if run.contains(wanted) {
                    wanted.len()
                } else if run.chars().count() >= 4 && wanted.contains(run) {
                    run.len()
                } else {
                    continue;
                };
                if best.as_ref().map_or(true, |(most, _)| shared > *most) {
                    let spot = spot(page, ts, Point::new(pos.x, pos.y - text.size), Size::new(text.width(), text.size * (1.0 + DESCENT)));
                    *best = Some((shared, spot));
                }
            }
            _ => {}
        }
    }
}

/// A box in a frame, as a box on the page.
fn spot(page: usize, ts: Transform, at: Point, size: Size) -> Spot {
    let (mut l, mut r, mut t, mut b) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (x, y) in [(at.x, at.y), (at.x + size.x, at.y), (at.x, at.y + size.y), (at.x + size.x, at.y + size.y)] {
        let p = Point::new(x, y).transform(ts);
        l = l.min(p.x.to_pt());
        r = r.max(p.x.to_pt());
        t = t.min(p.y.to_pt());
        b = b.max(p.y.to_pt());
    }
    Spot { page, left: l, top: t, width: r - l, height: b - t }
}

/// Collects what the pages print that comes from one file.
struct Walk<'a> {
    source: &'a Source,
    page: usize,
    order: usize,
    /// The last span looked up, as neighbouring letters share theirs.
    last: Option<(Span, Option<(usize, usize, bool)>)>,
    placed: Vec<Placed>,
}

impl Walk<'_> {
    /// Where a span is in the file: its bytes, and whether it is text whose
    /// letters each have their own place in it.
    fn range(&mut self, span: Span) -> Option<(usize, usize, bool)> {
        if span.id() != Some(self.source.id()) {
            return None;
        }
        if let Some((known, range)) = self.last {
            if known == span {
                return range;
            }
        }
        let range = self.source.find(span).map(|node| {
            let r = node.range();
            (r.start, r.end, matches!(node.kind(), SyntaxKind::Text | SyntaxKind::MathText))
        });
        self.last = Some((span, range));
        range
    }

    fn add(&mut self, start: usize, end: usize, content: bool, spot: Spot) {
        self.placed.push(Placed { start, end, order: self.order, content, spot });
        self.order += 1;
    }

    fn frame(&mut self, frame: &Frame, ts: Transform) {
        for &(pos, ref item) in frame.items() {
            match item {
                FrameItem::Group(group) => {
                    let ts = ts.pre_concat(Transform::translate(pos.x, pos.y)).pre_concat(group.transform);
                    self.frame(&group.frame, ts);
                }
                FrameItem::Text(text) => {
                    let mut line = None;
                    for glyph in &text.glyphs {
                        let Some((start, end, letters)) = self.range(glyph.span.0) else { continue };
                        let (start, end) = if letters {
                            let from = (start + usize::from(glyph.span.1)).min(end);
                            (from, (from + glyph.range().len()).min(end))
                        } else {
                            (start, end)
                        };
                        let page = self.page;
                        let spot = *line.get_or_insert_with(|| {
                            let size = Size::new(text.width(), text.size * (1.0 + DESCENT));
                            spot(page, ts, Point::new(pos.x, pos.y - text.size), size)
                        });
                        self.add(start, end, true, spot);
                    }
                }
                FrameItem::Image(_, size, span) => {
                    if let Some((start, end, _)) = self.range(*span) {
                        self.add(start, end, true, spot(self.page, ts, pos, *size));
                    }
                }
                FrameItem::Shape(shape, span) => {
                    if let Some((start, end, _)) = self.range(*span) {
                        let bbox = shape.geometry.bbox_size();
                        self.add(start, end, false, spot(self.page, ts, pos, bbox));
                    }
                }
                _ => {}
            }
        }
    }
}
