//! Drawing with WebGL2 (section 5.4 of the redesign plan): the sky and the ground, the tree as
//! instanced thin quads lit by the lights' colours, the lights as additive sprites, and snow.

mod shaders;

use glam::{Mat4, Vec3};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlBuffer, WebGlProgram, WebGlShader,
    WebGlTexture, WebGlVertexArrayObject,
};

use crate::tree::{Needle, Tree, TreeFrame};

/// Bytes per needle in the instance buffer.
pub const NEEDLE_STRIDE: usize = 48;
/// Lights per row of the light texture.
pub const LED_TEXTURE_WIDTH: usize = 1024;
const SNOW_FLAKES: usize = 420;

/// The instance data of the tree: needles, then wood.
pub fn pack_tree(tree: &Tree) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((tree.needles.len() + tree.wood.len()) * NEEDLE_STRIDE);
    for needle in tree.needles.iter().chain(&tree.wood) {
        pack_needle(needle, &mut bytes);
    }
    bytes
}

fn pack_needle(n: &Needle, out: &mut Vec<u8>) {
    let start = out.len();
    for v in n.base.to_array().into_iter().chain(n.dir.to_array()) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&n.width.to_le_bytes());
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    out.extend_from_slice(&[
        byte(n.albedo[0] * 3.0),
        byte(n.albedo[1] * 3.0),
        byte(n.albedo[2] * 3.0),
        byte(n.ao),
    ]);
    for (i, _) in n.lights {
        out.extend_from_slice(&i.to_le_bytes());
    }
    out.extend_from_slice(&u16::from(n.snow).to_le_bytes());
    out.extend_from_slice(&[
        byte(n.lights[0].1),
        byte(n.lights[1].1),
        byte(n.lights[2].1),
        0,
    ]);
    out.resize(start + NEEDLE_STRIDE, 0);
}

/// The snow flakes: position in their box (0..1) and a phase.
fn flakes() -> Vec<f32> {
    let mut rng = crate::tree::Rng::new(5);
    (0..SNOW_FLAKES * 4).map(|_| rng.unit()).collect()
}

fn compile(gl: &Gl, kind: u32, source: &str) -> Result<WebGlShader, String> {
    let shader = gl.create_shader(kind).ok_or("cannot create a shader")?;
    gl.shader_source(&shader, source);
    gl.compile_shader(&shader);
    if gl
        .get_shader_parameter(&shader, Gl::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(shader)
    } else {
        Err(gl.get_shader_info_log(&shader).unwrap_or_default())
    }
}

fn program(gl: &Gl, vs: &str, fs: &str) -> Result<WebGlProgram, String> {
    let program = gl.create_program().ok_or("cannot create a program")?;
    let vs = compile(gl, Gl::VERTEX_SHADER, vs)?;
    let fs = compile(gl, Gl::FRAGMENT_SHADER, fs)?;
    gl.attach_shader(&program, &vs);
    gl.attach_shader(&program, &fs);
    gl.link_program(&program);
    gl.delete_shader(Some(&vs));
    gl.delete_shader(Some(&fs));
    if gl
        .get_program_parameter(&program, Gl::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(program)
    } else {
        Err(gl.get_program_info_log(&program).unwrap_or_default())
    }
}

/// Creates the WebGL2 context of the canvas, or `None` without WebGL2.
pub fn context(canvas: &HtmlCanvasElement) -> Option<Gl> {
    let options = js_sys::Object::new();
    let set = |k: &str, v: JsValue| js_sys::Reflect::set(&options, &k.into(), &v);
    let _ = set("antialias", true.into());
    let _ = set("alpha", false.into());
    let _ = set("powerPreference", "high-performance".into());
    canvas
        .get_context_with_context_options("webgl2", &options)
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<Gl>().ok())
}

/// What a frame needs besides the GL objects.
pub struct FrameParams {
    pub view: Mat4,
    pub view_proj: Mat4,
    pub width: u32,
    pub height: u32,
    pub px_per_unit: f32,
    pub dpr: f32,
    pub frame: TreeFrame,
    /// Pixels from the top of the ground's edge under the tree.
    pub ground: f32,
    /// Centre of the tree in pixels from the top left, and its height in pixels.
    pub tree_center: (f32, f32),
    pub tree_px: f32,
    pub average: [f32; 3],
    pub time: f32,
    pub snow: bool,
}

pub struct Renderer {
    gl: Gl,
    background: WebGlProgram,
    tree: WebGlProgram,
    lights: WebGlProgram,
    snow: WebGlProgram,
    empty_vao: WebGlVertexArrayObject,
    tree_vao: WebGlVertexArrayObject,
    tree_buffer: WebGlBuffer,
    tree_count: i32,
    lights_vao: WebGlVertexArrayObject,
    lights_buffer: WebGlBuffer,
    lights_count: i32,
    snow_vao: WebGlVertexArrayObject,
    snow_buffer: WebGlBuffer,
    led_texture: WebGlTexture,
    led_rows: usize,
    sky_texture: WebGlTexture,
}

impl Renderer {
    pub fn new(gl: Gl) -> Result<Self, String> {
        let background = program(&gl, shaders::BACKGROUND_VS, shaders::BACKGROUND_FS)?;
        let tree = program(&gl, &shaders::tree_vs(), shaders::COLOR_FS)?;
        let lights = program(&gl, &shaders::lights_vs(), shaders::LIGHTS_FS)?;
        let snow = program(&gl, shaders::SNOW_VS, shaders::SNOW_FS)?;
        let vao = || {
            gl.create_vertex_array()
                .ok_or("cannot create a vertex array")
        };
        let buffer = || gl.create_buffer().ok_or("cannot create a buffer");
        let texture = || gl.create_texture().ok_or("cannot create a texture");

        let empty_vao = vao()?;

        let tree_vao = vao()?;
        let tree_buffer = buffer()?;
        gl.bind_vertex_array(Some(&tree_vao));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&tree_buffer));
        let stride = NEEDLE_STRIDE as i32;
        let float = |location: u32, size: i32, offset: i32| {
            gl.enable_vertex_attrib_array(location);
            gl.vertex_attrib_pointer_with_i32(location, size, Gl::FLOAT, false, stride, offset);
            gl.vertex_attrib_divisor(location, 1);
        };
        float(0, 3, 0);
        float(1, 3, 12);
        float(2, 1, 24);
        gl.enable_vertex_attrib_array(3);
        gl.vertex_attrib_pointer_with_i32(3, 4, Gl::UNSIGNED_BYTE, true, stride, 28);
        gl.vertex_attrib_divisor(3, 1);
        gl.enable_vertex_attrib_array(4);
        gl.vertex_attrib_i_pointer_with_i32(4, 4, Gl::UNSIGNED_SHORT, stride, 32);
        gl.vertex_attrib_divisor(4, 1);
        gl.enable_vertex_attrib_array(5);
        gl.vertex_attrib_pointer_with_i32(5, 4, Gl::UNSIGNED_BYTE, true, stride, 40);
        gl.vertex_attrib_divisor(5, 1);

        let lights_vao = vao()?;
        let lights_buffer = buffer()?;
        gl.bind_vertex_array(Some(&lights_vao));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&lights_buffer));
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 3, Gl::FLOAT, false, 12, 0);
        gl.vertex_attrib_divisor(0, 1);

        let snow_vao = vao()?;
        let snow_buffer = buffer()?;
        gl.bind_vertex_array(Some(&snow_vao));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&snow_buffer));
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 4, Gl::FLOAT, false, 16, 0);
        let flakes = flakes();
        // SAFETY: the view is used at once, before any allocation in this module.
        unsafe {
            let view = js_sys::Float32Array::view(&flakes);
            gl.buffer_data_with_array_buffer_view(Gl::ARRAY_BUFFER, &view, Gl::STATIC_DRAW);
        }
        gl.bind_vertex_array(None);

        let led_texture = texture()?;
        let sky_texture = texture()?;
        for t in [&led_texture, &sky_texture] {
            gl.bind_texture(Gl::TEXTURE_2D, Some(t));
            let filter = if std::ptr::eq(t, &led_texture) {
                Gl::NEAREST
            } else {
                Gl::LINEAR
            } as i32;
            gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, filter);
            gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MAG_FILTER, filter);
            gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_S, Gl::CLAMP_TO_EDGE as i32);
            gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_T, Gl::CLAMP_TO_EDGE as i32);
        }
        gl.pixel_storei(Gl::UNPACK_ALIGNMENT, 1);

        Ok(Self {
            gl,
            background,
            tree,
            lights,
            snow,
            empty_vao,
            tree_vao,
            tree_buffer,
            tree_count: 0,
            lights_vao,
            lights_buffer,
            lights_count: 0,
            snow_vao,
            snow_buffer,
            led_texture,
            led_rows: 0,
            sky_texture,
        })
    }

    /// Uploads the tree (from [`pack_tree`]) and the positions of the lights.
    pub fn set_tree(&mut self, instances: &[u8], lights: &[Vec3]) {
        let gl = &self.gl;
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.tree_buffer));
        gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, instances, Gl::STATIC_DRAW);
        self.tree_count = (instances.len() / NEEDLE_STRIDE) as i32;

        let positions: Vec<f32> = lights.iter().flat_map(|p| p.to_array()).collect();
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.lights_buffer));
        let bytes: Vec<u8> = positions.iter().flat_map(|v| v.to_le_bytes()).collect();
        gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, &bytes, Gl::STATIC_DRAW);
        self.lights_count = lights.len() as i32;

        self.led_rows = lights.len().div_ceil(LED_TEXTURE_WIDTH).max(1);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&self.led_texture));
        let empty = vec![0u8; LED_TEXTURE_WIDTH * self.led_rows * 3];
        let _ = gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
            Gl::TEXTURE_2D,
            0,
            Gl::RGB8 as i32,
            LED_TEXTURE_WIDTH as i32,
            self.led_rows as i32,
            0,
            Gl::RGB,
            Gl::UNSIGNED_BYTE,
            Some(&empty),
        );
    }

    /// Uploads the colours of the lights (three bytes each, in index order).
    pub fn set_leds(&self, leds: &[u8]) {
        let mut padded = leds.to_vec();
        padded.resize(LED_TEXTURE_WIDTH * self.led_rows * 3, 0);
        self.gl
            .bind_texture(Gl::TEXTURE_2D, Some(&self.led_texture));
        let _ = self
            .gl
            .tex_sub_image_2d_with_i32_and_i32_and_u32_and_type_and_opt_u8_array(
                Gl::TEXTURE_2D,
                0,
                0,
                0,
                LED_TEXTURE_WIDTH as i32,
                self.led_rows as i32,
                Gl::RGB,
                Gl::UNSIGNED_BYTE,
                Some(&padded),
            );
    }

    pub fn set_sky(&self, sky: &HtmlCanvasElement) {
        self.gl
            .bind_texture(Gl::TEXTURE_2D, Some(&self.sky_texture));
        let _ = self
            .gl
            .tex_image_2d_with_u32_and_u32_and_html_canvas_element(
                Gl::TEXTURE_2D,
                0,
                Gl::RGBA as i32,
                Gl::RGBA,
                Gl::UNSIGNED_BYTE,
                sky,
            );
    }

    fn uniform_location(
        &self,
        program: &WebGlProgram,
        name: &str,
    ) -> Option<web_sys::WebGlUniformLocation> {
        self.gl.get_uniform_location(program, name)
    }

    fn set_common(&self, program: &WebGlProgram, p: &FrameParams) {
        let gl = &self.gl;
        let u = |name| self.uniform_location(program, name);
        gl.uniform_matrix4fv_with_f32_array(
            u("u_view_proj").as_ref(),
            false,
            &p.view_proj.to_cols_array(),
        );
        gl.uniform_matrix4fv_with_f32_array(u("u_view").as_ref(), false, &p.view.to_cols_array());
        gl.uniform2f(u("u_viewport").as_ref(), p.width as f32, p.height as f32);
        gl.uniform1f(u("u_px_per_unit").as_ref(), p.px_per_unit);
        gl.uniform1i(u("u_leds").as_ref(), 0);
        gl.uniform1i(u("u_led_width").as_ref(), LED_TEXTURE_WIDTH as i32);
    }

    pub fn draw(&self, p: &FrameParams) {
        let gl = &self.gl;
        gl.viewport(0, 0, p.width as i32, p.height as i32);
        gl.clear_color(0.016, 0.031, 0.114, 1.0);
        gl.depth_mask(true);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT);

        // Sky and ground.
        gl.disable(Gl::DEPTH_TEST);
        gl.disable(Gl::BLEND);
        gl.use_program(Some(&self.background));
        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&self.sky_texture));
        let u = |name| self.uniform_location(&self.background, name);
        gl.uniform1i(u("u_sky").as_ref(), 0);
        gl.uniform2f(u("u_size").as_ref(), p.width as f32, p.height as f32);
        gl.uniform1f(u("u_ground").as_ref(), p.ground);
        gl.uniform2f(u("u_tree").as_ref(), p.tree_center.0, p.tree_center.1);
        gl.uniform1f(u("u_tree_px").as_ref(), p.tree_px);
        gl.uniform3f(
            u("u_average").as_ref(),
            p.average[0],
            p.average[1],
            p.average[2],
        );
        gl.bind_vertex_array(Some(&self.empty_vao));
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);

        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&self.led_texture));

        // The tree.
        gl.enable(Gl::DEPTH_TEST);
        gl.depth_func(Gl::LEQUAL);
        gl.use_program(Some(&self.tree));
        self.set_common(&self.tree, p);
        let u = |name| self.uniform_location(&self.tree, name);
        gl.uniform1f(u("u_min_px").as_ref(), 0.9 * p.dpr.max(1.0));
        let axis = p.frame;
        gl.uniform3f(
            u("u_axis").as_ref(),
            axis.center_x,
            axis.base,
            axis.center_z,
        );
        gl.uniform1f(u("u_exposure").as_ref(), 7.0);
        gl.uniform1f(u("u_bulb").as_ref(), 1.4);
        gl.bind_vertex_array(Some(&self.tree_vao));
        gl.draw_arrays_instanced(Gl::TRIANGLE_STRIP, 0, 4, self.tree_count);

        // The lights: a wide faint glow, then the bulbs.
        gl.enable(Gl::BLEND);
        gl.blend_func(Gl::ONE, Gl::ONE);
        gl.depth_mask(false);
        gl.use_program(Some(&self.lights));
        self.set_common(&self.lights, p);
        let u = |name| self.uniform_location(&self.lights, name);
        gl.uniform1f(u("u_min_px").as_ref(), 2.5 * p.dpr.max(1.0));
        gl.uniform1f(u("u_radius").as_ref(), 0.028 * p.frame.height);
        gl.bind_vertex_array(Some(&self.lights_vao));
        for (scale, alpha) in [(3.2, 0.09), (1.0, 1.0)] {
            gl.uniform1f(u("u_scale").as_ref(), scale);
            gl.uniform1f(u("u_alpha").as_ref(), alpha);
            gl.draw_arrays_instanced(Gl::TRIANGLE_STRIP, 0, 4, self.lights_count);
        }

        // Falling snow.
        if p.snow {
            gl.blend_func(Gl::ONE, Gl::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(&self.snow));
            let u = |name| self.uniform_location(&self.snow, name);
            gl.uniform_matrix4fv_with_f32_array(
                u("u_view_proj").as_ref(),
                false,
                &p.view_proj.to_cols_array(),
            );
            let h = p.frame.height;
            gl.uniform3f(
                u("u_box_min").as_ref(),
                p.frame.center_x - 1.3 * h,
                p.frame.base - 0.05 * h,
                p.frame.center_z - 1.3 * h,
            );
            gl.uniform3f(u("u_box_size").as_ref(), 2.6 * h, 1.5 * h, 2.6 * h);
            gl.uniform1f(u("u_time").as_ref(), p.time);
            gl.uniform1f(u("u_px").as_ref(), 0.006 * h * p.px_per_unit);
            gl.bind_vertex_array(Some(&self.snow_vao));
            gl.draw_arrays(Gl::POINTS, 0, SNOW_FLAKES as i32);
        }

        gl.bind_vertex_array(None);
        gl.depth_mask(true);
    }

    /// Frees the GL objects.
    pub fn destroy(&self) {
        let gl = &self.gl;
        for p in [&self.background, &self.tree, &self.lights, &self.snow] {
            gl.delete_program(Some(p));
        }
        for v in [
            &self.empty_vao,
            &self.tree_vao,
            &self.lights_vao,
            &self.snow_vao,
        ] {
            gl.delete_vertex_array(Some(v));
        }
        for b in [&self.tree_buffer, &self.lights_buffer, &self.snow_buffer] {
            gl.delete_buffer(Some(b));
        }
        gl.delete_texture(Some(&self.led_texture));
        gl.delete_texture(Some(&self.sky_texture));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_needle_takes_one_stride() {
        let tree = crate::tree::grow(&[Vec3::new(0.1, 0.0, 0.2), Vec3::new(-0.2, 0.5, 0.0)], 0.1);
        let bytes = pack_tree(&tree);
        assert_eq!(
            bytes.len(),
            (tree.needles.len() + tree.wood.len()) * NEEDLE_STRIDE
        );
        let first = &tree.needles[0];
        assert_eq!(
            f32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            first.base.x
        );
        assert_eq!(
            f32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            first.width
        );
        assert_eq!(
            u16::from_le_bytes(bytes[32..34].try_into().unwrap()),
            first.lights[0].0
        );
        assert_eq!(
            u16::from_le_bytes(bytes[38..40].try_into().unwrap()),
            u16::from(first.snow)
        );
    }
}
