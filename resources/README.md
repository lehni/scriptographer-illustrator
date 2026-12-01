# Resources

- `tool.svg`: the Scriptographer tool's icon in Illustrator's toolbox: VectorCraft's pencil (`assets/icons/dc-scriptographer-tool.svg`, storytold/vectorcraft, MIT OR Apache-2.0), its strokes outlined by hand, as toolbar icons are fills only.
- `cursor.svg`: the Scriptographer tool's cursor: the original Scriptographer's pencil, as VectorCraft traces it (`crates/ui-egui/src/cursors.rs`, MIT OR Apache-2.0).
- `icons/`: the panels' icons, from VectorCraft's `assets/icons` (storytold/vectorcraft), as its Scriptographer panels use them:
  - `dc-scriptographer-tool.svg`, `dc-scriptographer-tool-active.svg`: VectorCraft's own drawings, MIT OR Apache-2.0.
  - The others: Lucide (https://lucide.dev, lucide-static v1.49.0, header kept in each file), ISC, `icons/LICENSE-lucide.txt`.
- `paper-js.png`: the Paper.js logo in About Scriptographer, from VectorCraft's `assets/scriptographer/paper-js.png` (storytold/vectorcraft): Jürg Lehni, the author of the Paper.js logo (https://paperjs.org/about/paper-js.gif, converted to PNG), MIT, as VectorCraft's `ASSETS.md` records it.
- The Scriptographer panel's Examples folder isn't kept here: `cargo xtask bundle` copies VectorCraft's `assets/scriptographer/examples` (MIT, its `LICENSE.txt` with them; provenance in VectorCraft's `ASSETS.md`) from the checkout the runtime comes from into the bundle's `Resources/Examples`.
