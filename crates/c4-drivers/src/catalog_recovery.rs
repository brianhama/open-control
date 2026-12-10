//! Both tiers use the catalogue's bounded flat-file index and its existing
//! confinement checks. This is source selection, not descriptor synthesis.
use super::{CatalogConfig, CatalogError, Entry, index};
use std::collections::BTreeMap;

pub(super) fn registered_native_agent<'a>(
    item: &c4_project::Item,
    registry: &'a Option<BTreeMap<String, String>>,
) -> Option<&'a str> {

    (item.item_type == 9)
        .then_some(())
        .and_then(|_| registry.as_ref()?.get(&item.name))
        .map(String::as_str)
        .filter(|library| !library.is_empty() && *library != "lua_gen")
}

pub(super) fn index_package_tiers(
    config: &CatalogConfig,
) -> Result<BTreeMap<String, Vec<Entry>>, CatalogError> {
    let mut primary = index(
        &config.package_roots,
        &["c4i", "c4z"],
        config.limits.max_entries_per_root,
    )?;
    let fallback = index(
        &config.fallback_package_roots,
        &["c4i", "c4z"],
        config.limits.max_entries_per_root,
    )?;
    for (name, mut candidates) in fallback {
        if primary.contains_key(&name) {
            continue;
        }
        for candidate in &mut candidates {
            // Artifact indices address primary roots followed by fallback
            // roots. Native roots retain their separate existing index space.
            candidate.root_index += config.package_roots.len();
        }
        primary.insert(name, candidates);
    }
    Ok(primary)
}
