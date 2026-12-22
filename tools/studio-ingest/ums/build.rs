fn main() {
    let path = "../../../crates/wenlan-cli/src/commands/terminal_sections.rs";
    println!("cargo:rerun-if-changed={path}");
    let src = std::fs::read_to_string(path).unwrap();
    let file = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("sections.rs");
    std::fs::write(file, src.replace("//!", "//")).unwrap();
}
