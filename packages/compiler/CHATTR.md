# Chattr Labs modifications

This is a modified build of `@myriaddreamin/typst-ts-web-compiler` from
[typst.ts](https://github.com/Myriad-Dreamin/typst.ts) v0.7.0, made by Chattr
Labs for click-to-source in a Typst preview. It is not an official typst.ts
release. The original work is © Myriad-Dreamin and the typst.ts contributors,
licensed under the Apache License 2.0 (see `LICENSE`). The changes are under
the same license.

## Changes

- `src/jump.rs` (new): `IncrServer.jump_from_click(page, x, y)` resolves a
  click on a page of the last compiled document to a source position:
  - Text under the click comes first, then text within 24pt of it, then
    shapes, images and links via `typst_ide::jump_from_click`. That way a
    click on a citation or a reference goes to it in the source, not to what
    it links to, and a page or block background doesn't hide the text on it.
  - A glyph's box reaches a quarter of the font size below the baseline,
    for descenders and the gap under lines set tight.
  - Text with no place in the project's own files comes back as
    `{ text, index, near, others }`. This is a string a template styled,
    which Typst gives no span, or text a package wrote: a label, a heading's
    number or a printed e-mail address. `near` is the nearest of the
    project's own text on the same line, and `others` is the line's other
    unplaced text.
- `src/jump.rs`, the way back: `IncrServer.locate(path, offset, previous?)`
  gives the boxes on the pages of what is written at a source position:
  prose, math, table cells, captions, footnotes, citations, images, and
  strings a template prints. What is printed nearest in the same paragraph
  counts too; a `#set` line or an unused helper gives nothing. A heading also
  printed in the contents or a running header gives only the heading.
- `src/incr.rs`: `IncrServer` keeps the last two compiled documents and
  worlds and exposes `jump_from_click(page, x, y, previous?)`. With
  `previous`, the click is answered from the document before the last, so
  a preview that hasn't drawn the newest document yet gets answers for the
  layout it shows.
- `src/lib.rs`: declares the module and passes the world to `IncrServer::update`.
- `Cargo.toml`: depends on `typst-ide`.
- `package.json`: version `0.7.0+chattr.4` and this note.

## Versions

- `0.7.0+chattr.4`: `locate`, from the source to the pages.
- `0.7.0+chattr.3`: keeps the previous document too (`previous` argument).
- `0.7.0+chattr.2`: text before shapes, text near the click, the descender
  zone, package text, and `near`/`others` for unplaced text.
- `0.7.0+chattr.1`: first build with `jump_from_click`.

## Building

    wasm-pack build --target web --scope myriaddreamin -- --no-default-features --features web,misc --config "target.wasm32-unknown-unknown.rustflags=['--remap-path-prefix=$HOME=/build']"
    node ../tools/wasm-debundle.mjs
    npm pack
