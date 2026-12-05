use aether_core::creature_ai::archetype::load_archetypes;
use std::path::Path;

#[test]
fn validates_archetypes_from_an_external_content_pack() {
    let Some(path) = std::env::var_os("AETHER_EXTERNAL_ARCHETYPES") else {
        println!("SKIPPED: AETHER_EXTERNAL_ARCHETYPES is unset");
        return;
    };
    let path = match Path::new(&path).canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("SKIPPED: external archetype file is absent");
            return;
        }
        Err(error) => panic!("could not resolve external archetype file: {error:?}"),
    };
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .canonicalize()
        .unwrap();
    assert!(
        !path.starts_with(workspace),
        "expected a content pack outside the engine"
    );
    let text = std::fs::read_to_string(path).expect("read external archetypes");
    let archetypes = load_archetypes(&text).expect("validate external archetypes");
    assert!(!archetypes.is_empty());
    println!("validated {} external archetypes", archetypes.len());
}
