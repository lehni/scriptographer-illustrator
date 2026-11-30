# Scriptographer for Illustrator

Paper.js scripts in Adobe Illustrator, with Scriptographer's runtime.

## Building

The build reads the Illustrator SDK from a local folder, by default `../adobe/Adobe Illustrator 2026 SDK` (set `ILLUSTRATOR_SDK` to use another). The SDK's licence allows it for internal development only: it never enters this repository.

```sh
cargo xtask bundle [--release]
```

builds the plug-in as `target/plug-ins/Scriptographer.aip`. Set Illustrator's additional plug-ins folder (Settings › Plug-ins & Scratch Disks) to `target/plug-ins` to load it. It logs to `~/Library/Logs/Scriptographer.log`.

Illustrator loads only a Mach-O bundle (`-bundle`) that carries a `PkgInfo` and an `.rsrc` resource file of its name, even an empty one, next to its PiPL in `Resources/pipl/plugin.pipl`.

## Automation

Scripts reach the plug-in through ExtendScript's script messages: `app.sendScriptMessage("Scriptographer", "run", source)` runs `source` in the console, on the active document, and returns what it printed, its errors as `Error: …` lines. From the shell:

```sh
osascript -e 'tell application id "com.adobe.illustrator" to do javascript "app.sendScriptMessage(\"Scriptographer\", \"run\", \"print(project.layers.length)\")"'
```
