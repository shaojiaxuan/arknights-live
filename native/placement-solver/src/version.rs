//! The game-data version the env runs on (stronghold-rl econ/version.mjs, 2026-12-02): ECON_VERSION, default
//! act3autochess@V3_1 — every path as before. Version-bound econ tables (operator-keyed: cycle_dps2.json, zones.json,
//! rates*.json, loadout.json, full/vocab.json): V3_1 reads them from econ/, another version from econ/versions/<tag>/.
//! The raw data: SH_DATA_DIR, else ECON_DATA_DIR, else <SP_REPO or third_party/Stronghold-Protocol>/data/versions/<slug>.

pub const BASE_VERSION: &str = "act3autochess@V3_1";
/// training/econ/ of this repository (stronghold-rl econ/), found from the crate directory at build time
pub const ECON_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../training/econ/");
/// the Stronghold-Protocol checkout (scripts/fetch_upstream.sh); SP_REPO overrides it at run time
pub const SP_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../third_party/Stronghold-Protocol/");

fn env_nonempty(k: &str) -> Option<String> { std::env::var(k).ok().filter(|s| !s.is_empty()) }
/// ECON_VERSION (default act3autochess@V3_1)
pub fn version() -> String { env_nonempty("ECON_VERSION").unwrap_or_else(|| BASE_VERSION.to_string()) }
pub fn is_base() -> bool { version() == BASE_VERSION }
/// act3autochess-v3_1_1 (Stronghold-Protocol data/versions/<slug>)
pub fn slug() -> String { version().replace('@', "-").to_lowercase() }
/// v3_1_1
pub fn tag() -> String { let v = version(); v.split('@').nth(1).unwrap_or(&v).to_lowercase() }
/// econPath(name): a version-bound econ table; another version's table must exist
pub fn econ_path(name: &str) -> String {
    if is_base() { return format!("{}{}", ECON_DIR, name); }
    let p = format!("{}versions/{}/{}", ECON_DIR, tag(), name);
    if !std::path::Path::new(&p).exists() { panic!("ECON_VERSION {}: missing {} (node econ/versions/build_version.mjs {})", version(), p, version()); }
    p
}
/// the raw data directory of the version
pub fn data_dir() -> String {
    if let Some(d) = env_nonempty("SH_DATA_DIR").or_else(|| env_nonempty("ECON_DATA_DIR")) { return d; }
    let root = env_nonempty("SP_REPO").map(|r| format!("{}/", r.trim_end_matches('/'))).unwrap_or_else(|| SP_DIR.to_string());
    format!("{}data/versions/{}", root, slug())
}
