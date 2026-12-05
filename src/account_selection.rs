// SPDX-License-Identifier: MPL-2.0

use crate::config::Config;
use crate::model::ProviderId;

/// Drops repeated ids, keeping the first of each, so a dedupe that maps two
/// selected accounts onto one survivor selects it once.
pub fn dedupe_selected_ids(ids: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
}

pub fn select_account_after_login(config: &mut Config, provider: ProviderId, account_id: String) {
    let ids = config.selected_account_ids_mut(provider);
    ids.clear();
    ids.push(account_id);
}
