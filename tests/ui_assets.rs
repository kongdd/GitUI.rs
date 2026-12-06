use std::sync::Arc;

use gpui::{AssetSource, SvgRenderer};
use gpui_component::{IconName, IconNamed};
use gpui_kit_assets::Assets;

#[test]
fn ai_sparkles_rasterize_in_both_colors() {
    let svg = include_bytes!("../src/workspace/view/icons/sparkles.svg");
    let image = SvgRenderer::new(Arc::new(Assets)).render_single_frame(svg, 2.).unwrap();
    let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
    for color in [[0xbd, 0x6f, 0x17, 0xff], [0xbd, 0x85, 0x33, 0xff]] {
        assert!(pixels.contains(&color));
    }
}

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
