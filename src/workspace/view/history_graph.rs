use std::sync::Arc;

use gitui_rs::history_graph::HistoryGraph;
use gpui::{
    Bounds, PathBuilder, Pixels, Point, Window, canvas, fill, point, prelude::*, px, rgb, size,
};

const COLORS: [u32; 5] = [0x39a8ff, 0xa478f5, 0xef5ca3, 0xff9800, 0x54c64d];
const WIDTH_SCALE: f32 = 0.75;

pub(super) fn row(graph: &Arc<HistoryGraph>, index: usize) -> impl IntoElement {
    let graph = graph.clone();
    let span = graph.lanes.saturating_sub(1) as f32;
    let unscaled_step = 10_f32.min(90. / span.max(1.));
    let step = unscaled_step * WIDTH_SCALE;
    let rightmost_lane = graph.rows[index].rightmost_lane() as f32;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let row = &graph.rows[index];
            let x = |lane| bounds.left() + px(9. * WIDTH_SCALE + step * lane as f32);
            let center = bounds.center().y;
            let node = point(x(row.node), center);
            let working_link = |lane| lane == 0 && graph.head.is_some_and(|head| index <= head + 1);
            for &lane in &row.through {
                edge(
                    window,
                    point(x(lane), bounds.top()),
                    point(x(lane), bounds.bottom()),
                    lane,
                    working_link(lane),
                );
            }
            for &lane in &row.incoming {
                edge(window, point(x(lane), bounds.top()), node, lane, working_link(lane));
            }
            for &lane in row.outgoing.iter().rev() {
                edge(window, node, point(x(lane), bounds.bottom()), lane, index == 0);
            }

            let width = px(unscaled_step * 0.9);
            let origin = node - point(width / 2., width / 2.);
            let square = Bounds::new(origin, size(width, width));
            window.paint_quad(fill(square, rgb(color(row.node))).corner_radii(px(2.)));
        },
    )
    .h_full()
    .ml(px(4.))
    .w(px(21. * WIDTH_SCALE + step * rightmost_lane))
    .flex_shrink_0()
}

fn edge(window: &mut Window, from: Point<Pixels>, to: Point<Pixels>, lane: usize, dashed: bool) {
    let mut path = PathBuilder::stroke(px(1.));
    if dashed {
        path = path.dash_array(&[px(3.), px(3.)]);
    }
    path.move_to(from);
    if from.x == to.x {
        path.line_to(to);
    } else {
        let mid = (from.y + to.y) / 2.;
        path.cubic_bezier_to(to, point(from.x, mid), point(to.x, mid));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(if dashed { 0x65b9ef } else { color(lane) }));
    }
}

pub(super) fn color(lane: usize) -> u32 {
    COLORS[lane % COLORS.len()]
}
