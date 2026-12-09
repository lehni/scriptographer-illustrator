# The document bridge

Status: proposal, for review. Implements Paper.js's `Host` (`src/hosted/Hosting.ts` as of the hosting rework, acc73e823; the host-facing interface is the same in the build the runtime vendors now).

## What it does

Each open Illustrator document is a project whose `project.host` reads Illustrator's art on demand, and whose changes (`project.trackChanges`, `takeChanges()`) go back to the art when a script has run. As in VectorCraft's bridge (`host.rs`, `writeback.rs`, `binding.rs`), adapted; unlike it, no snapshots or worker: the SDK is main-thread only and scripts run on the main thread, so the host functions call the suites directly.

## Reading: the `Host` functions

- `getChildren(key)`: the records of a container's children, bottom first, as `HostColumns`: `keys`, `types` (Layer, Group, Path, CompoundPath, PointText, AreaText, PathText, SymbolItem, Raster, HostItem for everything not mapped yet), `flags` (selected, visible, locked, clipMask, guide), `names`. `null` is the document: its layers.
- `getContent(key)`: the item's Paper.js JSON: segments (y negated), closed, fill and stroke (flat colours, gradients and patterns, width, cap, join, miter, dash, fill rule), opacity, blend mode; text with its runs, paragraphs, text path and layout (a linked frame gives the keys it's `linked` with instead of its story); a symbol instance its matrix and `["@symbol/<name>"]`; raster art its matrix and size.
- `getStory(key)`: a linked frame's story, its runs and paragraphs, once for all its frames.
- `getImage(key)`: raster art's pixels, in a canvas of its size, as straight RGBA.
- `getBounds(key)`: bounds, stroke bounds, rough bounds (`AIArtSuite::GetArtTransformBounds` with the matching flags).
- `getAncestorKeys(key)`: parent chain, for `getItemByKey`.
- `getDefinition(key)` / `getDefinitionKeys(class)`: the document's symbols, keyed `symbol/<name>`, as `SymbolDefinition`s of their art (with its clip groups), and its patterns, keyed `pattern/<name>`, as `PatternDefinition`s of their art and tile size. Illustrator repeats a pattern's tile in a grid: a script's pattern goes in as one cell of its repeat with its tiles, as Paper.js's SVG export writes patterns, and reads back as that cell. Illustrator takes the bounds of the art as the tile, also where it's clipped, so tiles that reach beyond the cell, as shifted and overlapping ones do, aren't written yet: they'd need cutting at the cell's edges, as the Pattern Options panel does. Its solid and gradient swatches, keyed `swatch/<name>`, are `SwatchDefinition`s: global process and spot colours are Illustrator's custom colours, which art refers to as Paper.js's colours do to global swatches; its other swatches, gradient ones always, aren't global. A changed gradient swatch gets a new gradient, as gradients the bridge writes to art do: the old one, which art may still use, stays under another name.

## Writing: `takeChanges()` after each run

In one undo step named after the script (`AIUndoSuite`):
- inserted items: new art at their place (`NewArt` with the neighbour as `prep`), then their key set to it;
- changed content: segments and style written again; changed attributes: visible, locked, name, opacity;
- removed items: `DisposeArt`; reordered: `ReorderArt`;
- `project.currentStyle`: what the script changed of it goes to Illustrator's current style (`SetCurrentPathStyle`), which also paints the selected art, as the Swatches panel does.

## Keys

Decided 2026-11-30: UIDs (`AIUIDSuite`), as art handles change across undo and made the old Scriptographer buggy. Paper.js keys are numbers, so the bridge keeps a table: each key a counter, standing for a UID (`GetArtUID`), which finds its art again through a UID reference (`AIUIDREFSuite`, `GetReferencedArt`), also after undo. Art that has no UID yet gets one when the bridge first reads it; that doesn't mark the document as modified (checked in Illustrator 2026 with a script that only reads).

## Staying current

Before each run, `project.currentStyle` is Illustrator's current style (`GetCurrentPathStyle`: the selection's, or the style new art gets), so new items take it, as in Scriptographer; `project.currentTextStyle` is the Type tool's, black without a stroke.

Between runs the user edits the document: on Illustrator's change notifiers (art changed, selection, undo/redo, document switch), the project is invalidated (`project.invalidate()` with the changed containers, or a full reload of the layers when it can't tell), so scripts never see stale items.

## Scope

Layers, groups, paths and compound paths, their selection and paint (flat colours, gradients and patterns); text (point, area and on a path, linked into stories, with character and paragraph styles, columns and text wrap); symbols; raster art, also placed (linked) images, as rasters with `linked` set, embedded by `embed()`. Not yet: Paper.js's balanced line wrap, which Illustrator has no counterpart for. Paragraph styles go through version 101 of the ATE ParaFeatures suite: the 2026 SDK header's later version doesn't match the table Illustrator registers.

## Layout

`crates/plugin/src/bridge/`: `mod.rs` (binding a document to a project, the host functions), `read.rs` (art to records and JSON), `write.rs` (changes to art). `art.rs` and the console's `WeakSet` go when it lands. Code adapted from VectorCraft's bridge keeps its MIT/Apache-2.0 notice.
