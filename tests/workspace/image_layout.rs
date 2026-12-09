use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    Context, IntoElement, Pixels, Render, RenderImage, TestApp, Window, canvas, div, prelude::*, px,
};

struct MeasuredPane {
    image: Arc<RenderImage>,
    height: Rc<Cell<Pixels>>,
}

impl Render for MeasuredPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        div().size_full().child(
            div()
                .relative()
                .w(px(240.))
                .child(super::image_pane("Before", Some(&self.image), true))
                .child(
                    canvas(move |bounds, _, _| height.set(bounds.size.height), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                ),
        )
    }
}

#[test]
fn image_label_does_not_add_vertical_space() {
    let image = Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::new(96, 120))]));
    let height = Rc::new(Cell::new(px(0.)));
    let mut app = TestApp::new();
    let mut window = app.open_window(|_, _| MeasuredPane { image, height: height.clone() });
    window.draw();
    assert_eq!(height.get(), px(128.));
}
