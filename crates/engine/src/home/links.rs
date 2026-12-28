//! Community and project links (shown in Help ▸, the About dialog, the start screen and the
//! header's Discord button).

pub const APP_NAME: &str = "EffectCraft";
pub const DISCORD: &str = "";
pub const WEBSITE: &str = "";
pub const APP_PAGE: &str = "";
pub const GITHUB: &str = "";
pub const ISSUES: &str = "";

/// Sibling apps of the ArtCraft family: (name, what it is, GitHub repo, app page).
pub const SIBLINGS: &[(&str, &str)] = &[];

pub fn github_of(slug: &str) -> String {
    format!("{slug}")
}
pub fn page_of(slug: &str) -> String {
    format!("{slug}")
}
