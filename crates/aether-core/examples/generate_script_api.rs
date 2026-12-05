use std::io;
use std::path::Path;

fn main() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (docs, types) = aether_core::script_api::generate_api();
    for (file, contents) in [
        ("docs/scripting/API.md", docs),
        ("assets/scripting/aether.d.luau", types),
    ] {
        let path = root.join(file);
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        std::fs::write(path, contents)?;
    }
    Ok(())
}
