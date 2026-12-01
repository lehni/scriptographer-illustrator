use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-env-changed=ILLUSTRATOR_SDK");
    println!("cargo:rerun-if-changed=wrapper.hpp");
    let Ok(sdk) = env::var("ILLUSTRATOR_SDK") else {
        println!(
            "cargo::error=ILLUSTRATOR_SDK must point to a local Illustrator SDK (see .cargo/config.toml)"
        );
        return;
    };
    let api = PathBuf::from(sdk).join("illustratorapi");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    if let Err(error) = generate(&api, &out) {
        println!("cargo::error={error}");
    }
}

fn generate(api: &Path, out: &Path) -> Result<(), String> {
    let header = out.join("sdk.hpp");
    fs::write(&header, constants_header(api)?).map_err(|error| error.to_string())?;
    let sysroot = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .map_err(|error| format!("xcrun failed: {error}"))?;
    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    bindgen::Builder::default()
        .header(header.display().to_string())
        .clang_args([
            "-x",
            "c++",
            "-std=c++17",
            "-DMAC_ENV",
            "-mmacosx-version-min=13.0",
        ])
        .clang_arg(format!("-isysroot{sysroot}"))
        .clang_arg(format!("-I{manifest}"))
        .clang_args(
            ["illustrator", "pica_sp", "ate"].map(|dir| format!("-I{}", api.join(dir).display())),
        )
        .allowlist_type("(SP|AI)\\w*(Suite|Message|MessageData|Ref|Handle)")
        .allowlist_var("k(SP|AI|CallerAI|SelectorAI)\\w*")
        .allowlist_var("k\\w*MenuGroup")
        .allowlist_type("AIArtType|AISymbolRegistrationPoint|AIRasterRecord|AISlice|AITile|ai::RasterColorSpace")
        .allowlist_type("AIArtUserAttr|AIArtBoundsOptions|AIEventModifersValue|AIStyleFilterPreferredInputArtType|AIStyleFilterFlags|AIUIThemeSelector|AIUIComponentColor|AIToolOptions|AITimerOptions|AITransformArtOptions|AIRealMatrix|AIDrawArtData|AIDrawArtOutputTypeValue|AIDrawArtFlagsValue|AIColorConvertOptions|AIGradientStop|AIGradientStyle")
        .allowlist_var("kNoTool|kToolWants\\w*|k(Linear|Radial)Gradient")
        // The text engine's suites, which have no prefix:
        .allowlist_type("(ATE::)?(TextRange|TextRunsIterator|TextFramesIterator|CharFeatures|ParaFeatures[12]?|Story|TextFrame|Font|ApplicationPaint)Suite|AITextType|(ATE::)?(ParagraphJustification|FrameAlignment)")
        .allowlist_var("k(TextRange|TextRunsIterator|TextFramesIterator|CharFeatures|ParaFeatures|Story|TextFrame|Font|ApplicationPaint)Suite\\w*")
        .allowlist_var("CONSTANT_k\\w*")
        .parse_callbacks(Box::new(Constants))
        .opaque_type("std::.*")
        // The suites are tables of function pointers: the SDK's C++ classes' methods would need
        // its sources linked in.
        .with_codegen_config(bindgen::CodegenConfig::TYPES | bindgen::CodegenConfig::VARS)
        .generate_cstr(true)
        .generate_comments(false)
        .layout_tests(false)
        .derive_default(true)
        .generate()
        .map_err(|error| format!("generating the bindings failed: {error}"))?
        .write_to_file(out.join("bindings.rs"))
        .map_err(|error| format!("writing the bindings failed: {error}"))
}

/// The SDK defines its suites' versions with a function-like macro (`AIAPI_VERSION(4)`) and its
/// error codes as four characters (`'S!Fd'`), which bindgen doesn't read: the header the bindings
/// are generated from declares these macros again as constants, for clang to evaluate.
fn constants_header(api: &Path) -> Result<String, String> {
    let mut versions = std::collections::BTreeSet::new();
    let mut codes = std::collections::BTreeSet::new();
    for dir in ["illustrator", "pica_sp", "ate"] {
        let entries = fs::read_dir(api.join(dir)).map_err(|error| error.to_string())?;
        let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths
            .iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "h"))
        {
            // Some headers aren't UTF-8 (Latin-1 in comments):
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            for line in text.lines() {
                let mut words = line.split_whitespace();
                if words.next() != Some("#define") {
                    continue;
                }
                let Some(name) = words.next() else {
                    continue;
                };
                let Some(value) = words.next() else {
                    continue;
                };
                if !name.starts_with('k') {
                    continue;
                }
                if value.len() == 6 && value.starts_with('\'') && value.ends_with('\'') {
                    codes.insert(name.to_owned());
                } else if name
                    .trim_end_matches(|c: char| c.is_ascii_digit())
                    .ends_with("Version")
                    && value.parse::<u32>().is_err()
                {
                    // Plain numbers bindgen reads itself.
                    versions.insert(name.to_owned());
                }
            }
        }
    }
    let mut header = String::from("#include \"wrapper.hpp\"\n");
    for (names, kind) in [(versions, "unsigned int"), (codes, "int")] {
        for name in names {
            header.push_str(&format!(
                "#ifdef {name}\nconstexpr {kind} CONSTANT_{name} = {name};\n#endif\n"
            ));
        }
    }
    Ok(header)
}

#[derive(Debug)]
struct Constants;

impl bindgen::callbacks::ParseCallbacks for Constants {
    fn item_name(&self, item: bindgen::callbacks::ItemInfo<'_>) -> Option<String> {
        item.name.strip_prefix("CONSTANT_").map(str::to_owned)
    }
}
