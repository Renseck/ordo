//! The user config (spec section 5).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `%APPDATA%\ordo\config.toml` or `$XDG_CONFIG_HOME/ordo/config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserConfig {
    /// The file-format major; must be one of [`crate::SCHEMA_MAJORS`].
    pub schema: u32,
    /// The state dir root: a path, or `"local"` for the OS default (spec section 4.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_dir: Option<String>,
}
