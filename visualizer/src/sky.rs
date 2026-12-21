//! The night sky behind the tree, as pixel art: painted once per resize, one canvas pixel per
//! pixel of the picture, into a 2D canvas that becomes a texture. Hard bands of colour,
//! single-pixel stars and a few sparkles, a moon with craters, and stepped hills on the horizon.

use wasm_bindgen::JsValue;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::tree::Rng;

/// Top and bottom colours of the sky's bands.
const SKY_TOP: [f64; 3] = [8.0, 12.0, 40.0];
const SKY_HORIZON: [f64; 3] = [48.0, 70.0, 140.0];
const SKY_BANDS: usize = 9;
/// Below the horizon, until the ground (drawn by the shader) covers it.
const BELOW: &str = "#0d1436";

fn rgb(c: [f64; 3]) -> JsValue {
    JsValue::from_str(&format!(
        "rgb({},{},{})",
        c[0].round(),
        c[1].round(),
        c[2].round()
    ))
}

/// Paints the sky into `canvas`, `width` by `height` pixels, with the horizon at `horizon`
/// pixels from the top.
pub fn paint(canvas: &HtmlCanvasElement, width: u32, height: u32, horizon: f64) -> Option<()> {
    use wasm_bindgen::JsCast;

    canvas.set_width(width);
    canvas.set_height(height);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    let (w, h) = (width as f64, height as f64);
    let horizon = horizon.clamp(1.0, h).floor();
    let mut rng = Rng::new(57);
    let mut r = || rng.unit() as f64;

    // Bands, darkest at the top.
    for i in 0..SKY_BANDS {
        let k = i as f64 / (SKY_BANDS - 1) as f64;
        let c = [0, 1, 2].map(|j| SKY_TOP[j] + (SKY_HORIZON[j] - SKY_TOP[j]) * k);
        ctx.set_fill_style(&rgb(c));
        let y = (horizon * i as f64 / SKY_BANDS as f64).floor();
        ctx.fill_rect(0.0, y, w, (horizon / SKY_BANDS as f64).ceil() + 1.0);
    }
    ctx.set_fill_style(&JsValue::from_str(BELOW));
    ctx.fill_rect(0.0, horizon, w, h - horizon);

    // Single-pixel stars, some warm, some dim.
    let stars = (w * horizon / 700.0).round() as usize;
    for _ in 0..stars {
        ctx.set_fill_style(&JsValue::from_str(if r() < 0.2 {
            "#ffe27a"
        } else {
            "#ffffff"
        }));
        ctx.set_global_alpha(if r() < 0.5 { 1.0 } else { 0.55 });
        let (x, y) = ((r() * w).floor(), (r().powf(1.3) * horizon * 0.85).floor());
        ctx.fill_rect(x, y, 1.0, 1.0);
    }
    ctx.set_global_alpha(1.0);
    // A few sparkles, five pixels across.
    ctx.set_fill_style(&JsValue::from_str("#ffffff"));
    for _ in 0..7 {
        let (x, y) = ((r() * w).floor(), (r() * horizon * 0.5).floor());
        ctx.fill_rect(x - 2.0, y, 5.0, 1.0);
        ctx.fill_rect(x, y - 2.0, 1.0, 5.0);
    }

    // The moon, between the tree and the parameters on a desktop.
    let radius = (h * 0.045).floor().max(6.0) as i32;
    let (mx, my) = ((w * 0.68).floor(), (horizon * 0.22).floor());
    let (rr, rf) = (radius * radius, radius as f64);
    for y in -radius..=radius {
        for x in -radius..=radius {
            if x * x + y * y > rr {
                continue;
            }
            let (fx, fy) = (x as f64, y as f64);
            let crater = (fx + rf * 0.3).powi(2) + (fy + rf * 0.2).powi(2) < rf * rf * 0.06
                || (fx - rf * 0.35).powi(2) + (fy - rf * 0.3).powi(2) < rf * rf * 0.03;
            ctx.set_fill_style(&JsValue::from_str(if crater {
                "#d8d0a0"
            } else {
                "#fbf4cf"
            }));
            ctx.fill_rect(mx + fx, my + fy, 1.0, 1.0);
        }
    }

    // Two layers of stepped hills on the horizon.
    for (k, (height_share, colour, step)) in [(0.11, "#1d2c5e", 7.0), (0.06, "#26397a", 5.0)]
        .into_iter()
        .enumerate()
    {
        ctx.set_fill_style(&JsValue::from_str(colour));
        let mut x = 0.0;
        while x < w {
            let hill =
                (h * height_share * (0.55 + 0.45 * (x / w * 7.0 + k as f64 * 2.3).sin())).floor();
            ctx.fill_rect(x, horizon - hill, step, hill + 2.0);
            x += step;
        }
    }
    Some(())
}
