use sha2::{Digest, Sha256};

#[test]
fn source_manifest_pins_cp6_core_bytes() {
    const EXPECTED: &str = "4db2f440c1b8f5dae1221975a5a8a20a9f1036c35d58e416b654949e18aee88f";
    let actual = format!(
        "{:x}",
        Sha256::digest(include_bytes!("../../../crates/curve-math/src/core.rs"))
    );
    assert_eq!(actual, EXPECTED, "CP6 solver source changed");
    let manifest = include_str!("../../../docs/SOURCE_MANIFEST.md");
    assert!(
        manifest.contains(&format!("`{EXPECTED}`")),
        "SOURCE_MANIFEST must pin the tested source bytes"
    );
}
