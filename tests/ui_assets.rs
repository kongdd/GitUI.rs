use std::sync::Arc;

use gpui::{AssetSource, SvgRenderer};
use gpui_component::{IconName, IconNamed};
use gpui_kit_assets::Assets;

#[test]
fn submenu_chevrons_rasterize_from_bundled_assets() {
    let assets = Arc::new(Assets);
    let renderer = SvgRenderer::new(assets.clone());
    for icon in [IconName::ChevronRight, IconName::ChevronLeft] {
        let path = icon.path();
        let svg = assets.load(&path).unwrap().unwrap();
        let image = renderer.render_single_frame(&svg, 1.).unwrap();
        assert!(
            image.as_bytes(0).unwrap().iter().skip(3).step_by(4).any(|&alpha| alpha > 0),
            "{path} should render visible pixels"
        );
    }
}
