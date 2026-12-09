# Scriptographer for Illustrator

Paper.js scripts in Adobe Illustrator, with Scriptographer's runtime.

## Installing

Scriptographer runs in Illustrator 2026 on macOS. Unzip the release and move `Scriptographer.aip` into Illustrator's `Plug-ins` folder (`/Applications/Adobe Illustrator 2026/Plug-ins`), then restart Illustrator. Its tool is in the toolbar, its panel under Window › Scriptographer.

## Building

The build reads the Illustrator SDK from a local folder, by default `../adobe/Adobe Illustrator 2026 SDK` (set `ILLUSTRATOR_SDK` to use another). The SDK's licence allows it for internal development only: it never enters this repository.

```sh
cargo xtask bundle [--release]
```

builds the plug-in as `target/plug-ins/Scriptographer.aip`, and `cargo xtask release` zips a release build of it with the licence as `target/Scriptographer-<version>.zip`. Set Illustrator's additional plug-ins folder (Settings › Plug-ins & Scratch Disks) to `target/plug-ins` to load it. It logs to `~/Library/Logs/Scriptographer.log`.

Illustrator loads only a Mach-O bundle (`-bundle`) that carries a `PkgInfo` and an `.rsrc` resource file of its name, even an empty one, next to its PiPL in `Resources/pipl/plugin.pipl`.

## Overlay

What scripts draw over the document goes to Illustrator's annotator, as vectors where it can and as images where it can't. Clipping in that drawing is ignored, so clipped content shows whole. The annotator clips only its own drawing, whose points are whole view points, and not the art Illustrator draws for it.

## Automation

Scripts reach the plug-in through ExtendScript's script messages: `app.sendScriptMessage("Scriptographer", "run", source)` runs `source` in the console, on the active document, and returns what it printed, its errors as `Error: …` lines. From the shell:

```sh
osascript -e 'tell application id "com.adobe.illustrator" to do javascript "app.sendScriptMessage(\"Scriptographer\", \"run\", \"print(project.layers.length)\")"'
```

## Testing

`cargo xtask test-illustrator [prefix]` runs the tests in `tests/illustrator` against Illustrator with the plug-in loaded, each in a new RGB document it closes after. It starts Illustrator hidden, with the control channel (`SCRIPTOGRAPHER_CONTROL`, see `crates/plugin/src/control.rs`), and refuses while an Illustrator without it runs. A test's blocks run in order: `//@paper` PaperScript in the console, `//@jsx` ExtendScript, `//@file` the script file or package its line names, as the panel runs it, `//@tool` the Scriptographer tool's events, one a line, `//@overlay` whether the overlay shows anything, and `//@expect` what the block before it printed.

Hidden, Illustrator now and then crashes in its own code as ExtendScript adds a test's document (`Connection is invalid` from AppleScript): run the suite again. Adding the next document before closing the last one avoids that, but breaks ExtendScript's text attributes in the new document after test 12.

The Scriptographer panel's Examples are VectorCraft's (`assets/scriptographer/examples` in the checkout the runtime comes from), which `cargo xtask bundle` copies into the bundle.
