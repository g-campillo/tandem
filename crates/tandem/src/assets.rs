//! The assets every window draws from: Tandem's own icons under `icons/tandem/`, and
//! GPUI Kit's whole Lucide catalog for every other path.
use gpui_kit::assets::AllAssets;
use gpui_kit::{AssetSource, SharedString};
use std::borrow::Cow;

/// The Model Context Protocol logo, which marks MCP tool calls in the chat.
pub const MCP_ICON: &str = "icons/tandem/mcp.svg";

/// Tandem's own icons: each one's path and SVG text.
const OWN_ICONS: &[(&str, &[u8])] = &[(MCP_ICON, include_bytes!("../resources/icons/mcp.svg"))];

/// Tandem's asset source: its own icons first, then GPUI Kit's catalog.
pub struct TandemAssets;

impl AssetSource for TandemAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match OWN_ICONS.iter().find(|(own, _)| *own == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(*bytes))),
            None => AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = AllAssets.list(path)?;
        paths.extend(
            OWN_ICONS
                .iter()
                .map(|(own, _)| *own)
                .filter(|own| own.starts_with(path))
                .map(SharedString::from),
        );
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::{MCP_ICON, TandemAssets};
    use gpui_kit::AssetSource;
    use gpui_kit::assets::IconName;

    #[test]
    fn loads_its_own_icons_and_the_lucide_catalog() {
        let mcp = TandemAssets
            .load(MCP_ICON)
            .unwrap()
            .expect("the MCP logo loads");
        assert_eq!(&*mcp, include_bytes!("../resources/icons/mcp.svg"));
        assert!(mcp.starts_with(b"<svg"));
        assert!(
            TandemAssets
                .load(&IconName::Terminal.path())
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn an_unknown_path_is_an_error() {
        assert!(TandemAssets.load("icons/no-such-icon.svg").is_err());
    }

    #[test]
    fn lists_its_own_icons_with_the_catalog() {
        let icons = TandemAssets.list("icons/").unwrap();
        assert!(icons.iter().any(|path| path == MCP_ICON));
        assert!(icons.iter().any(|path| path == "icons/terminal.svg"));
        assert_eq!(TandemAssets.list("icons/tandem/").unwrap(), vec![MCP_ICON]);
    }
}
