//! The night sky behind the tree, painted once per resize into a 2D canvas that becomes a
//! texture: the gradient, stars, blurred distant market lights and a warm haze at the horizon.

use std::f64::consts::TAU;

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::tree::Rng;

const WARM: [&str; 6] = [
    "255,190,90",
    "255,150,70",
    "255,220,140",
    "255,110,90",
    "120,170,255",
    "200,120,255",
];

/// Paints the sky into `canvas`, `width` by `height` pixels, with the horizon at `horizon`
/// pixels from the top. `dpr` scales the sizes of stars and lights.
pub fn paint(
    canvas: &HtmlCanvasElement,
    width: u32,
    height: u32,
    horizon: f64,
    dpr: f64,
) -> Option<()> {
    canvas.set_width(width);
    canvas.set_height(height);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    let (w, h) = (width as f64, height as f64);
    let mut rng = Rng::new(11);
    let mut r = || rng.unit() as f64;

    let gradient = ctx.create_linear_gradient(0.0, 0.0, 0.0, h);
    let _ = gradient.add_color_stop(0.0, "#03061a");
    let _ = gradient.add_color_stop(0.55, "#0b1438");
    let _ = gradient.add_color_stop((horizon / h).clamp(0.56, 0.98) as f32, "#1c2a5e");
    let _ = gradient.add_color_stop(1.0, "#1c2a5e");
    ctx.set_fill_style(&gradient);
    ctx.fill_rect(0.0, 0.0, w, h);

    // Stars, about one per 2,600 CSS px², some warm.
    let stars = (w * h / (2600.0 * dpr * dpr)).round() as usize;
    for _ in 0..stars {
        let x = r() * w;
        let y = r().powf(1.3) * horizon * 0.95;
        let radius = (if r() < 0.08 { 1.3 } else { 0.6 }) * dpr * (0.6 + r() * 0.6);
        ctx.set_global_alpha(0.25 + r() * 0.65);
        ctx.set_fill_style(&JsValue::from_str(if r() < 0.15 {
            "#ffe7b8"
        } else {
            "#dfe8ff"
        }));
        ctx.begin_path();
        let _ = ctx.arc(x, y, radius, 0.0, TAU);
        ctx.fill();
    }
    // A few bright four-point stars.
    ctx.set_global_alpha(0.75);
    ctx.set_stroke_style(&JsValue::from_str("#ffe9c2"));
    ctx.set_line_width(dpr);
    for _ in 0..6 {
        let (x, y) = (r() * w, r() * horizon * 0.55);
        let length = (5.0 + r() * 6.0) * dpr;
        ctx.begin_path();
        ctx.move_to(x - length, y);
        ctx.line_to(x + length, y);
        ctx.move_to(x, y - length);
        ctx.line_to(x, y + length);
        ctx.stroke();
    }
    ctx.set_global_alpha(1.0);

    // Distant market lights, mostly around the horizon.
    ctx.save();
    ctx.set_filter(&format!("blur({}px)", 3.0 * dpr));
    for _ in 0..70 {
        let x = r() * w;
        let y = if r() < 0.75 {
            horizon - (r() + r() - 1.0).abs() * 0.16 * h
        } else {
            horizon - r() * 0.45 * h
        };
        let radius = (8.0 + r() * 26.0) * dpr * (w / (1400.0 * dpr) + 0.4).min(1.3);
        let colour = WARM[(r() * WARM.len() as f64) as usize % WARM.len()];
        ctx.set_fill_style(&JsValue::from_str(&format!(
            "rgba({colour},{:.2})",
            0.12 + r() * 0.28
        )));
        ctx.begin_path();
        let _ = ctx.arc(x, y, radius, 0.0, TAU);
        ctx.fill();
    }
    ctx.restore();

    // Warm haze at the horizon.
    if let Ok(haze) = ctx.create_radial_gradient(w / 2.0, horizon, 0.0, w / 2.0, horizon, w * 0.7) {
        let _ = haze.add_color_stop(0.0, "rgba(90,60,40,0.35)");
        let _ = haze.add_color_stop(1.0, "rgba(90,60,40,0)");
        ctx.set_fill_style(&haze);
        ctx.fill_rect(0.0, 0.0, w, h);
    }
    Some(())
}
