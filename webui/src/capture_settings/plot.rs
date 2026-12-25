//! The positions of a capture from one side, over the ones in use: dots, not another 3D scene.

use std::fmt::Write;

use yew::{Html, Properties, html};

pub type Point = (f64, f64, f64);

const WIDTH: f64 = 260.0;
const HEIGHT: f64 = 256.0;
const MARGIN: f64 = 12.0;

/// How the API gives a light without a position.
pub fn has_position(point: &Point) -> bool {
    *point != (-1.0, -1.0, -1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Front,
    Right,
}

impl Side {
    fn across(self, &(x, _, z): &Point) -> f64 {
        match self {
            Side::Front => x,
            // From there, what is in front is on the left.
            Side::Right => -z,
        }
    }
}

/// Pixels for one unit of the positions, so that all of them fit, from any side.
pub fn scale(points: &[Point]) -> f64 {
    let extent = points
        .iter()
        .filter(|point| has_position(point))
        .map(|(x, y, z)| x.abs().max(y.abs()).max(z.abs()))
        .fold(0.0, f64::max);
    (WIDTH.min(HEIGHT) / 2.0 - MARGIN) / if extent > 0.0 { extent } else { 1.0 }
}

/// One path for all of the dots, which is far cheaper than an element for each.
fn dots(points: &[Point], side: Side, scale: f64) -> String {
    let mut path = String::new();
    for point in points.iter().filter(|point| has_position(point)) {
        let x = WIDTH / 2.0 + side.across(point) * scale;
        let y = HEIGHT / 2.0 - point.1 * scale;
        let _ = write!(path, "M{x:.1} {y:.1}h0");
    }
    path
}

#[derive(Properties, PartialEq)]
pub struct PlotProps {
    pub side: Side,
    pub points: Vec<Point>,
    pub in_use: Vec<Point>,
    pub scale: f64,
    pub label: String,
}

#[yew::function_component(Plot)]
pub fn plot(props: &PlotProps) -> Html {
    let dots = |points: &[Point]| dots(points, props.side, props.scale);
    html! {
        <figure>
            <svg class="plot" viewBox={format!("0 0 {WIDTH} {HEIGHT}")} role="img"
                aria-label={props.label.clone()}>
                <path class="middle" d={format!("M{} 8V{}", WIDTH / 2.0, HEIGHT - 8.0)} />
                <path class="dots in-use" d={dots(&props.in_use)} />
                <path class="dots" d={dots(&props.points)} />
            </svg>
            <figcaption class="control-desc">{ &props.label }</figcaption>
        </figure>
    }
}
