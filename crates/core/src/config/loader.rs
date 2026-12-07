//! `ConfigLoader` and `parse_manifest` (SDS §4.3).

use super::{ConfigLoader, EffectiveConfig, LocalSettings, Manifest};
use crate::diag::{Checked, Diagnostics, Origin};
use crate::layout::Layout;
use crate::path::HomePath;

pub(super) fn load_local(
    loader: &ConfigLoader<'_>,
    config_dir: &HomePath,
    diags: &mut Diagnostics,
) -> Checked<LocalSettings> {
    let _ = (loader.fs, config_dir, diags);
    todo!("§4.3 load_local")
}

pub(super) fn load_layout(
    loader: &ConfigLoader<'_>,
    diags: &mut Diagnostics,
) -> Checked<(LocalSettings, Layout)> {
    let _ = (loader.host, diags);
    todo!("§4.3 load_layout")
}

pub(super) fn load(
    loader: &ConfigLoader<'_>,
    layout: &Layout,
    diags: &mut Diagnostics,
) -> EffectiveConfig {
    let _ = (loader, layout, diags);
    todo!("§4.3 load")
}

pub(super) fn parse_manifest(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<Manifest> {
    let _ = (text, origin, diags);
    todo!("§4.3 parse_manifest")
}
