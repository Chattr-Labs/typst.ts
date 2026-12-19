# Chattr Labs modifications

This is a modified build of `@myriaddreamin/typst-ts-web-compiler` from
[typst.ts](https://github.com/Myriad-Dreamin/typst.ts) v0.7.0, made by Chattr
Labs for click-to-source in a Typst preview. It is not an official typst.ts
release. The original work is © Myriad-Dreamin and the typst.ts contributors,
licensed under the Apache License 2.0 (see `LICENSE`). The changes are under
the same license.

## Changes

- `src/jump.rs` (new): `IncrServer.jump_from_click(page, x, y)` resolves a
  click on a page of the last compiled document to a source position, using
  `typst_ide::jump_from_click` for shapes, images and links. Text comes first,
  so a click on a citation or reference goes to it in the source. Text with
  no span (a string a template styled) comes back as `{ text, index }`, and a
  click near text snaps to the nearest glyph.
- `src/incr.rs`: `IncrServer` keeps the last compiled document and world and
  exposes `jump_from_click`.
- `src/lib.rs`: declares the module and passes the world to `IncrServer::update`.
- `Cargo.toml`: depends on `typst-ide`.
- `package.json`: version `0.7.0+chattr.1` and this note.

## Building

    wasm-pack build --target web --scope myriaddreamin -- --no-default-features --features web,misc
    node ../tools/wasm-debundle.mjs
    npm pack
