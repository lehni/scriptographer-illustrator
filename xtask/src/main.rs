//! The repository's tasks: `cargo xtask bundle [--release]` builds the plug-in as an Illustrator
//! plug-in bundle, target/plug-ins/Scriptographer.aip: a folder of its own, for Illustrator's
//! additional plug-ins folder. `cargo xtask release` zips a release build of it with the licence.

mod illustrator_test;
mod pipl;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

/// The plug-in's name, as Illustrator lists it and as its bundle is named.
const NAME: &str = "Scriptographer";
const ENTRY_POINT: &str = "PluginMain";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("bundle") => bundle(args.iter().any(|arg| arg == "--release")),
        Some("release") => release(),
        Some("test-illustrator") => illustrator_test::run(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
            args.get(1).map(String::as_str),
        ),
        _ => Err(
            "usage: cargo xtask bundle [--release] | release | test-illustrator [name]".to_owned(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn bundle(release: bool) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut build = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned()));
    build
        .current_dir(&root)
        .args(["build", "--package", "scriptographer-illustrator"]);
    if release {
        build.arg("--release");
    }
    run(&mut build)?;

    let target = root
        .join("target")
        .join(if release { "release" } else { "debug" });
    let bundle = root.join("target/plug-ins").join(format!("{NAME}.aip"));
    let contents = bundle.join("Contents");
    let _ = fs::remove_dir_all(&bundle);
    for dir in ["MacOS", "Resources/pipl", "Resources/svg", "Resources/txt"] {
        fs::create_dir_all(contents.join(dir)).map_err(|error| error.to_string())?;
    }
    copy(&target.join(NAME), &contents.join("MacOS").join(NAME))?;
    write(&contents.join("Info.plist"), info_plist().as_bytes())?;
    // Illustrator only loads bundles that carry their type and creator here too.
    write(&contents.join("PkgInfo"), b"ARPIART5")?;
    // Illustrator only loads bundles with a resource file of their name, even an empty one.
    write(
        &contents.join("Resources").join(format!("{NAME}.rsrc")),
        &empty_resource_file(),
    )?;
    write(
        &contents.join("Resources/pipl/plugin.pipl"),
        &pipl::encode(NAME, ENTRY_POINT),
    )?;
    // The tool's icons, which the plug-in names by their resource IDs (`tool::ICON` and
    // `tool::DARK_ICON`): the pencil is in colour, the same in light and dark UIs.
    let icon =
        fs::read_to_string(root.join("resources/tool.svg")).map_err(|error| error.to_string())?;
    write(
        &contents.join("Resources/svg/ScriptographerTool_N@2x.svg"),
        icon.as_bytes(),
    )?;
    write(
        &contents.join("Resources/svg/ScriptographerTool_D@2x.svg"),
        icon.as_bytes(),
    )?;
    write(
        &contents.join("Resources/txt/IDToFile.txt"),
        b"16000.svg\t\tScriptographerTool_N@2x.svg\n16001.svg\t\tScriptographerTool_D@2x.svg\n",
    )?;
    // The Scriptographer panel's Examples, VectorCraft's, from its checkout next to this one:
    let examples = root.join("../scriptographer-vectorcraft/assets/scriptographer/examples");
    copy_dir(&examples, &contents.join("Resources/Examples"))?;
    run(Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle))?;
    println!("{}", bundle.canonicalize().unwrap_or(bundle).display());
    Ok(())
}

/// Zips the release bundle and the licence in a folder named after the version, as
/// target/Scriptographer-<version>.zip.
fn release() -> Result<(), String> {
    bundle(true)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let name = format!("{NAME}-{}", env!("CARGO_PKG_VERSION"));
    let folder = root.join("target/release").join(&name);
    let _ = fs::remove_dir_all(&folder);
    copy_dir(
        &root.join("target/plug-ins").join(format!("{NAME}.aip")),
        &folder.join(format!("{NAME}.aip")),
    )?;
    copy(&root.join("LICENSE.txt"), &folder.join("LICENSE.txt"))?;
    let zip = root.join("target").join(format!("{name}.zip"));
    let _ = fs::remove_file(&zip);
    // ditto keeps the bundle's code signature, without the resource forks Finder would add.
    run(Command::new("ditto")
        .args(["-c", "-k", "--norsrc", "--keepParent"])
        .arg(&folder)
        .arg(&zip))?;
    println!("{}", zip.canonicalize().unwrap_or(zip).display());
    Ok(())
}

/// Copies the folder `from` and what's in it to `to`.
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("{}: {error}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))? {
        let path = entry.map_err(|error| error.to_string())?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if path.is_dir() {
            copy_dir(&path, &to.join(name))?;
        } else {
            copy(&path, &to.join(name))?;
        }
    }
    Ok(())
}

fn info_plist() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>{NAME}</string>
	<key>CFBundleIdentifier</key>
	<string>com.scriptographer.illustrator</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>{NAME}</string>
	<key>CFBundlePackageType</key>
	<string>ARPI</string>
	<key>CFBundleSignature</key>
	<string>ART5</string>
	<key>CFBundleShortVersionString</key>
	<string>{version}</string>
	<key>CFBundleVersion</key>
	<string>{version}</string>
	<key>CFBundleSupportedPlatforms</key>
	<array>
		<string>MacOSX</string>
	</array>
	<key>CSResourcesFileMapped</key>
	<true/>
	<key>LSRequiresCarbon</key>
	<true/>
</dict>
</plist>
"#
    )
}

/// A resource file with no resources, in the data fork: a header naming where the (empty) data
/// and the map are, 240 reserved bytes, then the map, which repeats the header and lists no types.
fn empty_resource_file() -> Vec<u8> {
    const MAP_OFFSET: u32 = 256;
    const MAP_LENGTH: u32 = 30;
    let mut header = Vec::new();
    for number in [MAP_OFFSET, MAP_OFFSET, 0, MAP_LENGTH] {
        header.extend(number.to_be_bytes());
    }
    let mut bytes = header.clone();
    bytes.resize(MAP_OFFSET as usize, 0);
    bytes.extend(header);
    // The next map's handle and the file's reference number, both set by the system, and the
    // map's attributes.
    bytes.extend([0; 8]);
    // The offsets of the type list and of the name list, from the map's start, then the number
    // of types minus one.
    bytes.extend(28u16.to_be_bytes());
    bytes.extend(30u16.to_be_bytes());
    bytes.extend(u16::MAX.to_be_bytes());
    bytes
}

fn run(command: &mut Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("{command:?}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} failed: {status}"))
    }
}

fn copy(from: &Path, to: &PathBuf) -> Result<(), String> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| format!("copying {}: {error}", from.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|error| format!("writing {}: {error}", path.display()))
}
