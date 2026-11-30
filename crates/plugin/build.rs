fn main() {
    // Illustrator loads plug-ins as Mach-O bundles.
    println!("cargo:rustc-link-arg-bins=-bundle");
}
