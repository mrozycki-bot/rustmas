//! The 3D view of the lights in the WebUI: a spruce grown around the lights, on snow under a
//! starry sky, drawn with WebGL2 as pixel art. See `docs/webui-redesign-plan.md`, sections 4.6
//! and 5.2–5.4, and section 9 for the pixel-art look.
//!
//! [`Visualizer`] runs its own `requestAnimationFrame` loop on a canvas and listens to the
//! backend's frames; the page drives the camera through its methods.

mod camera;
mod frames;
mod gl;
mod sky;
pub mod tree;

use std::{cell::RefCell, rc::Rc};

pub use camera::{CameraView, Focus};
use glam::Vec3;
use url::Url;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::HtmlCanvasElement;

use camera::Camera;
use frames::Frames;
use gl::Renderer;
use tree::Tree;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Scales the number of needles: 1 on desktop, about 0.5 on phones.
    pub density: f32,
    /// CSS pixels per pixel of the picture, which is pixel art: drawn at this fraction of the
    /// canvas's CSS size and enlarged without smoothing (the page sets
    /// `image-rendering: pixelated` on the canvas).
    pub pixel_size: f32,
    /// No auto-rotate, falling snow or easing.
    pub reduced_motion: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            density: 1.0,
            pixel_size: 2.0,
            reduced_motion: false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this browser has no WebGL2")]
    NoWebGl2,
    #[error("WebGL2 failed: {0}")]
    Gl(String),
}

/// Points file coordinates to world units, and back: `z` is negated.
fn to_world(p: (f32, f32, f32)) -> Vec3 {
    Vec3::new(p.0, p.1, -p.2)
}

struct State {
    canvas: HtmlCanvasElement,
    sky: HtmlCanvasElement,
    renderer: Option<Renderer>,
    camera: Camera,
    tree: Tree,
    instances: Vec<u8>,
    leds: Vec<u8>,
    leds_changed: bool,
    sky_stale: bool,
    redraw: bool,
    size: (u32, u32),
    options: Options,
    last_time: Option<f64>,
    time: f32,
}

impl State {
    fn grow(&mut self, points: &[(f32, f32, f32)]) {
        let lights: Vec<Vec3> = points.iter().copied().map(to_world).collect();
        let started = js_sys::Date::now();
        self.tree = tree::grow(&lights, self.options.density);
        self.instances = gl::pack_tree(&self.tree);
        log::info!(
            "Grew a tree {:.2} wide of {} needles around {} lights in {:.0} ms",
            self.tree.width / self.tree.frame.height,
            self.tree.needles.len(),
            lights.len(),
            js_sys::Date::now() - started
        );
        self.camera.set_tree(
            self.tree.frame.middle(),
            self.tree.frame.height,
            self.tree.width,
        );
        self.leds = vec![0; lights.len() * 3];
        if let Some(renderer) = &mut self.renderer {
            renderer.set_tree(&self.instances, &self.tree.lights);
        }
        self.leds_changed = true;
        self.redraw = true;
    }

    fn restore_gl(&mut self) -> Result<(), Error> {
        let context = gl::context(&self.canvas).ok_or(Error::NoWebGl2)?;
        let mut renderer = Renderer::new(context).map_err(Error::Gl)?;
        renderer.set_tree(&self.instances, &self.tree.lights);
        self.renderer = Some(renderer);
        self.leds_changed = true;
        self.sky_stale = true;
        self.redraw = true;
        Ok(())
    }

    /// Follows the canvas's CSS size; whether it changed.
    fn fit(&mut self) -> bool {
        let scale = 1.0 / self.options.pixel_size.max(1.0);
        let css = (
            self.canvas.client_width().max(1) as f32,
            self.canvas.client_height().max(1) as f32,
        );
        let size = (
            ((css.0 * scale).round() as u32).max(1),
            ((css.1 * scale).round() as u32).max(1),
        );
        if size == self.size {
            return false;
        }
        self.size = size;
        self.canvas.set_width(size.0);
        self.canvas.set_height(size.1);
        self.camera.set_aspect(css.0 / css.1);
        self.sky_stale = true;
        true
    }

    fn average(&self) -> [f32; 3] {
        let n = (self.leds.len() / 3).max(1) as f32;
        let mut sum = [0.0f32; 3];
        for rgb in self.leds.as_chunks::<3>().0 {
            for (s, c) in sum.iter_mut().zip(rgb) {
                *s += *c as f32 / 255.0;
            }
        }
        sum.map(|s| s / n)
    }

    fn step(&mut self, now: f64) {
        let dt = self
            .last_time
            .map(|last| ((now - last) / 1000.0).clamp(0.0, 0.05) as f32)
            .unwrap_or(0.016);
        self.last_time = Some(now);
        let snow = !self.options.reduced_motion;
        if snow {
            self.time += dt;
        }
        let moved = self.camera.update(dt);
        let resized = self.fit();
        let Some(renderer) = &self.renderer else {
            return;
        };
        if self.leds_changed {
            renderer.set_leds(&self.leds);
            self.leds_changed = false;
            self.redraw = true;
        }
        if !(self.redraw || moved || resized || snow) {
            return;
        }
        self.redraw = false;

        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let frame = self.tree.frame;
        let base = Vec3::new(frame.center_x, frame.base, frame.center_z);
        // The snow's edge passes under the front of the tree's lowest branches.
        let towards_camera = (self.camera.position() - base) * Vec3::new(1.0, 0.0, 1.0);
        let front = base + towards_camera.normalize_or(Vec3::Z) * 0.3 * frame.height;
        let (_, ground) = self.camera.project(front);
        let (tx, ty) = self.camera.project(frame.middle());
        let (_, top) = self.camera.project(base + Vec3::Y * frame.height);
        let (_, foot) = self.camera.project(base);
        if self.sky_stale {
            let painted = sky::paint(
                &self.sky,
                self.size.0,
                self.size.1,
                (ground as f64 - 0.01) * h as f64,
            );
            if painted.is_some() {
                renderer.set_sky(&self.sky);
            }
            self.sky_stale = false;
        }
        renderer.draw(&gl::FrameParams {
            view: self.camera.view(),
            view_proj: self.camera.view_projection(),
            width: self.size.0,
            height: self.size.1,
            px_per_unit: self.camera.pixels_per_unit(h),
            frame,
            ground: (ground - 0.01) * h,
            tree_center: (tx * w, ty * h),
            tree_px: ((foot - top) * h).abs().max(1.0),
            average: self.average(),
            time: self.time,
            snow,
        });
    }
}

type EventListener = Closure<dyn FnMut(web_sys::Event)>;
type FrameLoop = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;

/// The visualizer running on a canvas. Dropping it stops the loop, closes the websocket and
/// frees the GL objects.
pub struct Visualizer {
    state: Rc<RefCell<State>>,
    frame_loop: FrameLoop,
    request: Rc<RefCell<Option<i32>>>,
    _frames: Frames,
    context_listeners: Vec<(&'static str, EventListener)>,
}

impl Visualizer {
    /// Starts drawing the lights at `points` (points file coordinates) on `canvas`, with the
    /// colours sent on the websocket at `frames`.
    pub fn new(
        canvas: HtmlCanvasElement,
        points: Vec<(f32, f32, f32)>,
        frames: Url,
        options: Options,
    ) -> Result<Self, Error> {
        let context = gl::context(&canvas).ok_or(Error::NoWebGl2)?;
        let renderer = Renderer::new(context).map_err(Error::Gl)?;
        let sky = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.create_element("canvas").ok())
            .and_then(|e| e.dyn_into::<HtmlCanvasElement>().ok())
            .ok_or_else(|| Error::Gl("cannot create a canvas for the sky".into()))?;
        let mut camera = Camera::new(Vec3::ZERO, 2.0);
        camera.reduced_motion = options.reduced_motion;
        let mut state = State {
            canvas: canvas.clone(),
            sky,
            renderer: Some(renderer),
            camera,
            tree: tree::grow(&[], 0.05),
            instances: Vec::new(),
            leds: Vec::new(),
            leds_changed: true,
            sky_stale: true,
            redraw: true,
            size: (0, 0),
            options,
            last_time: None,
            time: 0.0,
        };
        state.grow(&points);
        let state = Rc::new(RefCell::new(state));

        let frames = Frames::connect(frames.to_string(), {
            let state = Rc::downgrade(&state);
            move |frame: &[u8]| {
                if let Some(state) = state.upgrade() {
                    let mut state = state.borrow_mut();
                    frames::decode(frame, &mut state.leds);
                    state.leds_changed = true;
                }
            }
        });

        // Context loss: drop the GL objects, and build them again from the kept data.
        let mut context_listeners = Vec::new();
        let lost = Closure::<dyn FnMut(web_sys::Event)>::new({
            let state = Rc::downgrade(&state);
            move |event: web_sys::Event| {
                event.prevent_default();
                if let Some(state) = state.upgrade() {
                    state.borrow_mut().renderer = None;
                    log::warn!("The WebGL context was lost");
                }
            }
        });
        let restored = Closure::<dyn FnMut(web_sys::Event)>::new({
            let state = Rc::downgrade(&state);
            move |_| {
                if let Some(state) = state.upgrade()
                    && let Err(e) = state.borrow_mut().restore_gl()
                {
                    log::error!("Cannot restore the WebGL context: {e}");
                }
            }
        });
        for (name, closure) in [
            ("webglcontextlost", lost),
            ("webglcontextrestored", restored),
        ] {
            let _ = canvas.add_event_listener_with_callback(name, closure.as_ref().unchecked_ref());
            context_listeners.push((name, closure));
        }

        let frame_loop: FrameLoop = Rc::new(RefCell::new(None));
        let request = Rc::new(RefCell::new(None));
        *frame_loop.borrow_mut() = Some(Closure::<dyn FnMut(f64)>::new({
            let state = state.clone();
            let frame_loop = Rc::downgrade(&frame_loop);
            let request = request.clone();
            move |now: f64| {
                state.borrow_mut().step(now);
                if let Some(frame_loop) = frame_loop.upgrade() {
                    *request.borrow_mut() = request_frame(&frame_loop);
                }
            }
        }));
        *request.borrow_mut() = request_frame(&frame_loop);

        Ok(Self {
            state,
            frame_loop,
            request,
            _frames: frames,
            context_listeners,
        })
    }

    /// Grows the tree again around new points.
    pub fn set_points(&self, points: Vec<(f32, f32, f32)>) {
        self.state.borrow_mut().grow(&points);
    }

    /// Where the tree sits in the canvas.
    pub fn set_focus(&self, focus: Focus) {
        let mut state = self.state.borrow_mut();
        if state.camera.focus() != focus {
            state.camera.set_focus(focus);
            state.sky_stale = true;
            state.redraw = true;
        }
    }

    pub fn set_view(&self, view: CameraView) {
        self.state.borrow_mut().camera.set_view(view);
    }

    /// Turns the camera after a drag, in CSS pixels.
    pub fn orbit(&self, dx: f32, dy: f32) {
        let mut state = self.state.borrow_mut();
        state.camera.orbit(dx, dy);
        state.redraw = true;
    }

    pub fn zoom(&self, factor: f32) {
        let mut state = self.state.borrow_mut();
        state.camera.zoom(factor);
        state.redraw = true;
    }

    pub fn set_auto_rotate(&self, on: bool) {
        self.state.borrow_mut().camera.auto_rotate = on;
    }

    pub fn reset_camera(&self) {
        let mut state = self.state.borrow_mut();
        state.camera.reset();
        state.redraw = true;
    }

    /// The ray under a point of the canvas, in CSS pixels from its top left: origin and
    /// direction in the points file's coordinates.
    pub fn ray(&self, x: f32, y: f32) -> ([f32; 3], [f32; 3]) {
        let state = self.state.borrow();
        let width = state.canvas.client_width().max(1) as f32;
        let height = state.canvas.client_height().max(1) as f32;
        let (origin, direction) = state.camera.ray(x / width, y / height);
        (
            [origin.x, origin.y, -origin.z],
            [direction.x, direction.y, -direction.z],
        )
    }

    pub fn set_reduced_motion(&self, on: bool) {
        let mut state = self.state.borrow_mut();
        state.options.reduced_motion = on;
        state.camera.reduced_motion = on;
        state.redraw = true;
    }
}

fn request_frame(frame_loop: &FrameLoop) -> Option<i32> {
    let closure = frame_loop.borrow();
    web_sys::window()?
        .request_animation_frame(closure.as_ref()?.as_ref().unchecked_ref())
        .ok()
}

impl Drop for Visualizer {
    fn drop(&mut self) {
        if let (Some(id), Some(window)) = (self.request.borrow_mut().take(), web_sys::window()) {
            let _ = window.cancel_animation_frame(id);
        }
        // Breaks the loop's reference to itself.
        self.frame_loop.borrow_mut().take();
        let mut state = self.state.borrow_mut();
        for (name, closure) in self.context_listeners.drain(..) {
            let _ = state
                .canvas
                .remove_event_listener_with_callback(name, closure.as_ref().unchecked_ref());
        }
        if let Some(renderer) = state.renderer.take() {
            renderer.destroy();
        }
    }
}
