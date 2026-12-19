//! The committed `schema/v1/*.json` must equal the schemas generated from the types (hard rule
//! 12). Regenerate with `cargo run -p ordo-cli -- schema --write`.

use std::path::PathBuf;

#[test]
fn the_committed_schemas_match_the_types() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schema/v1");
    for name in ordo_model::SCHEMA_NAMES {
        let path = dir.join(format!("{name}.json"));
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e}; run `ordo schema --write`", path.display()));
        let generated = ordo_model::schema_json(name).unwrap_or_default();
        assert!(
            committed == generated,
            "{} is stale; run `cargo run -p ordo-cli -- schema --write`",
            path.display()
        );
    }
}
