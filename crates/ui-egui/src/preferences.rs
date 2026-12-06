//! User preference extraction and serialization helpers for `preferences.json` (`R31.3`).

/// Extract the persisted `compact_toolbar` preference from a `PreferencesFile.extra` map.
///
/// Defaults to `false` when absent or `null`.
///
/// # Errors
/// Returns an error if a present `"compact_toolbar"` entry is neither a boolean nor `null`.
pub fn extract_compact_toolbar_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>) -> Result<bool, String> {
    let Some(val) = extra.get("compact_toolbar") else {
        return Ok(false);
    };
    if val.is_null() {
        return Ok(false);
    }
    val.as_bool().ok_or_else(|| String::from("`compact_toolbar` preference must be a boolean"))
}

/// Store or clear the user's `compact_toolbar` preference inside a `PreferencesFile.extra` map.
pub fn write_compact_toolbar_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, compact: bool) {
    if compact {
        extra.insert(String::from("compact_toolbar"), serde_json::Value::Bool(true));
    } else {
        extra.remove("compact_toolbar");
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_compact_toolbar_from_preferences_extra, write_compact_toolbar_to_preferences_extra};

    #[test]
    fn compact_toolbar_preference_round_trips_and_validates() {
        let mut extra = serde_json::Map::new();
        assert_eq!(extract_compact_toolbar_from_preferences_extra(&extra), Ok(false));

        write_compact_toolbar_to_preferences_extra(&mut extra, true);
        assert_eq!(extra.get("compact_toolbar"), Some(&serde_json::Value::Bool(true)));
        assert_eq!(extract_compact_toolbar_from_preferences_extra(&extra), Ok(true));

        write_compact_toolbar_to_preferences_extra(&mut extra, false);
        assert!(!extra.contains_key("compact_toolbar"));
        assert_eq!(extract_compact_toolbar_from_preferences_extra(&extra), Ok(false));

        extra.insert(String::from("compact_toolbar"), serde_json::json!("invalid"));
        assert!(extract_compact_toolbar_from_preferences_extra(&extra).is_err());
    }
}
