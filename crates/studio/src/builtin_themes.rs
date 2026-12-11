//! The Omarchy theme palettes that ship with the studio. See `themes/CREDITS.md` for where they
//! come from. The files are embedded: the studio never reads Omarchy at run time.

/// Every built-in theme, by name, with the text of its `colors.toml`.
const THEMES: [(&str, &str); 24] = [
    (
        "anduril-bluechip",
        include_str!("../themes/anduril-bluechip.toml"),
    ),
    ("catppuccin", include_str!("../themes/catppuccin.toml")),
    (
        "catppuccin-latte",
        include_str!("../themes/catppuccin-latte.toml"),
    ),
    ("ethereal", include_str!("../themes/ethereal.toml")),
    ("everforest", include_str!("../themes/everforest.toml")),
    (
        "flexoki-light",
        include_str!("../themes/flexoki-light.toml"),
    ),
    ("gruvbox", include_str!("../themes/gruvbox.toml")),
    ("hackerman", include_str!("../themes/hackerman.toml")),
    ("jade-horse", include_str!("../themes/jade-horse.toml")),
    ("kanagawa", include_str!("../themes/kanagawa.toml")),
    ("last-horizon", include_str!("../themes/last-horizon.toml")),
    ("lumon", include_str!("../themes/lumon.toml")),
    ("lupine", include_str!("../themes/lupine.toml")),
    ("matte-black", include_str!("../themes/matte-black.toml")),
    ("miasma", include_str!("../themes/miasma.toml")),
    ("nord", include_str!("../themes/nord.toml")),
    ("retro-82", include_str!("../themes/retro-82.toml")),
    ("ristretto", include_str!("../themes/ristretto.toml")),
    ("rose-pine", include_str!("../themes/rose-pine.toml")),
    ("solitude", include_str!("../themes/solitude.toml")),
    ("starship", include_str!("../themes/starship.toml")),
    ("tokyo-night", include_str!("../themes/tokyo-night.toml")),
    ("vantablack", include_str!("../themes/vantablack.toml")),
    ("white", include_str!("../themes/white.toml")),
];

/// The names of the built-in themes, in alphabetical order.
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    THEMES.iter().map(|(name, _)| *name)
}

/// The palette text of a built-in theme.
pub(crate) fn find(name: &str) -> Option<&'static str> {
    THEMES
        .iter()
        .find(|(found, _)| *found == name)
        .map(|(_, text)| *text)
}
