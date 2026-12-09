# Parity with Scriptographer 2.9

What Scriptographer 2.9 offered in Illustrator that this plug-in doesn't yet, in the order to work through. Drawing goes through Paper.js 1.0, which covers and exceeds 2.9's own geometry, paths, text, symbols, gradients, rasters, tools, palettes, dialogs and annotators; this list is about Illustrator itself.

1. **Swatches.** 2.9's `document.swatches` read and added the Swatches panel's colours, gradients and patterns. Patterns already become swatches when a script uses them; Paper.js gets a class for swatches first; the API is settled.
2. **Menu items.** 2.9's scripts added their own menu items (`MenuItem`, `MenuGroup`). Scripts' commands go in palettes' menus now.
3. **Palette components.** 2.9's palettes also had hierarchy lists, dials and a few more ADM components that palettes here lack.
4. **Tracing.** 2.9's `Tracing` ran Illustrator's image tracing on raster art.

Not coming:
- Java, through `Packages`: the runtime is V8, with the web's APIs instead.
- Live shapes as such: the SDK can't read them (undocumented), so they read as paths.
