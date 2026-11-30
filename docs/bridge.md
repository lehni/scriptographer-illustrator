# The document bridge

Status: proposal, for review. Implements Paper.js's `Host` (`src/hosted/Hosting.ts` as of the hosting rework, acc73e823; the host-facing interface is the same in the build the runtime vendors now).

## What it does

Each open Illustrator document is a project whose `project.host` reads Illustrator's art on demand, and whose changes (`project.trackChanges`, `takeChanges()`) go back to the art when a script has run. As in VectorCraft's bridge (`host.rs`, `writeback.rs`, `binding.rs`), adapted; unlike it, no snapshots or worker: the SDK is main-thread only and scripts run on the main thread, so the host functions call the suites directly.

## Reading: the `Host` functions

- `getChildren(key)`: the records of a container's children, bottom first, as `HostColumns`: `keys`, `types` (Layer, Group, Path, CompoundPath, HostItem for everything not mapped yet), `flags` (selected, visible, locked, clipMask, guide), `names`. `null` is the document: its layers. Art has no per-object matrix, so no `matrices` (identity) until text, symbols and placed art come in.
- `getContent(key)`: the item's Paper.js JSON: segments (y negated), closed, fill and stroke (colour, width, cap, join, miter, dash), opacity, blend mode.
- `getBounds(key)`: bounds, stroke bounds, rough bounds (`AIArtSuite::GetArtTransformBounds` with the matching flags).
- `getAncestorKeys(key)`: parent chain, for `getItemByKey`.
- `getDefinition` / `getDefinitionKeys`: none yet (no symbols or patterns): empty.

## Writing: `takeChanges()` after each run

In one undo step named after the script (`AIUndoSuite`):
- inserted items: new art at their place (`NewArt` with the neighbour as `prep`), then their key set to it;
- changed content: segments and style written again; changed attributes: visible, locked, name, opacity;
- removed items: `DisposeArt`; reordered: `ReorderArt`.

## Keys

Decided 2026-11-30: UIDs (`AIUIDSuite`), as art handles change across undo and made the old Scriptographer buggy. Paper.js keys are numbers, so the bridge keeps a table: each key a counter, standing for a UID (`GetArtUID`), which finds its art again through a UID reference (`AIUIDREFSuite`, `GetReferencedArt`), also after undo. Art that has no UID yet gets one when the bridge first reads it; that doesn't mark the document as modified (checked in Illustrator 2026 with a script that only reads).

## Staying current

Between runs the user edits the document: on Illustrator's change notifiers (art changed, selection, undo/redo, document switch), the project is invalidated (`project.invalidate()` with the changed containers, or a full reload of the layers when it can't tell), so scripts never see stale items.

## Scope of the first increment

Layers, groups, paths, compound paths, their selection and basic paint (flat colours). Then text (ATE), symbols, gradients and patterns, placed and raster art. Tools, live effects and palettes build on it.

## Layout

`crates/plugin/src/bridge/`: `mod.rs` (binding a document to a project, the host functions), `read.rs` (art to records and JSON), `write.rs` (changes to art). `art.rs` and the console's `WeakSet` go when it lands. Code adapted from VectorCraft's bridge keeps its MIT/Apache-2.0 notice.
