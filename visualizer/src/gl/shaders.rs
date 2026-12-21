//! GLSL ES 3.00 shaders of the draw passes. The picture is pixel art: it is drawn at a fraction
//! of the CSS resolution and enlarged without smoothing, the ground and the tree are dithered to a
//! small palette, and lights and snowflakes are clusters of whole pixels.

/// Reads the colour of a light from the light texture (one texel per light).
const LED_FETCH: &str = r#"
uniform sampler2D u_leds;
uniform int u_led_width;
vec3 led(uint i) {
    int index = int(i);
    return texelFetch(u_leds, ivec2(index % u_led_width, index / u_led_width), 0).rgb;
}
"#;

/// Ordered (Bayer 4×4) dithering to a few levels per channel: the pixel-art palette.
const DITHER: &str = r#"
const float BAYER[16] = float[16](0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0,
    3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
// In a gamma of 2 rather than linearly, so that dark colours (most of the tree) keep their
// shades.
vec3 dither(vec3 c, float levels) {
    ivec2 p = ivec2(gl_FragCoord.xy) & 3;
    float b = (BAYER[p.y * 4 + p.x] + 0.5) / 16.0;
    vec3 q = floor(sqrt(clamp(c, 0.0, 1.0)) * (levels - 1.0) + b) / (levels - 1.0);
    return q * q;
}
"#;

pub const BACKGROUND_VS: &str = r#"#version 300 es
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

pub fn background_fs() -> String {
    format!(
        r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_sky;
uniform vec2 u_size;      // canvas, pixels
uniform float u_ground;   // the ground's edge under the tree, pixels from the top
uniform vec2 u_tree;      // centre of the tree, pixels from the top left
uniform float u_tree_px;  // height of the tree, pixels
uniform vec3 u_average;   // average colour of the lights
{DITHER}
out vec4 o_color;

void main() {{
    vec2 uv = vec2(v_uv.x, 1.0 - v_uv.y);
    vec2 px = floor(uv * u_size);
    vec3 color = texelFetch(u_sky, ivec2(px), 0).rgb;
    float h = u_size.y;
    // The snow's edge, in steps of four pixels.
    float u = floor(px.x / 4.0) * 4.0 / u_size.x;
    float edge = floor(u_ground + sin(u * 11.0) * h * 0.006 + pow(u - 0.5, 2.0) * h * 0.05);
    if (px.y >= edge) {{
        // Bands of snow, a white top row, darker towards the bottom.
        float t = clamp((px.y - edge - 1.0) / max(1.0, h - edge), 0.0, 1.0);
        float band = floor(t * 6.0) / 5.0;
        color = px.y < edge + 1.0 ? vec3(1.0)
            : mix(vec3(0.839, 0.886, 0.965), vec3(0.275, 0.337, 0.549), band);
        // A stepped pool of the lights' colour under the tree.
        // Tinted towards the lights' hue rather than brightened: the snow is light already.
        float m = max(u_average.r, max(u_average.g, u_average.b));
        vec3 hue = m > 0.001 ? u_average / m : vec3(0.0);
        vec2 q = (px - vec2(u_tree.x, edge + h * 0.015)) / vec2(u_tree_px * 0.55, u_tree_px * 0.05);
        float pool = ceil(max(0.0, 1.0 - max(abs(q.x), abs(q.y))) * 2.0) / 2.0;
        color = mix(color, color * mix(vec3(0.75), hue, 0.6), pool * min(1.0, m * 3.0) * 0.6);
    }} else {{
        // A faint halo behind the tree.
        float r = length(px - u_tree) / (u_tree_px * 0.92);
        color += min(vec3(1.0), u_average * 1.6) * 0.12 * max(0.0, 1.0 - r);
    }}
    o_color = vec4(dither(color, 9.0), 1.0);
}}
"#
    )
}

pub fn tree_vs() -> String {
    format!(
        r#"#version 300 es
precision highp float;
precision highp int;
layout(location = 0) in vec3 a_base;
layout(location = 1) in vec3 a_dir;
layout(location = 2) in float a_width;
layout(location = 3) in vec4 a_albedo;   // albedo * 3, ambient occlusion
layout(location = 4) in uvec4 a_leds;    // three lights, and 1 for snow
layout(location = 5) in vec4 a_weights;  // their strength
uniform mat4 u_view_proj;
uniform mat4 u_view;
uniform vec2 u_viewport;
uniform float u_px_per_unit;
uniform float u_min_px;
uniform vec3 u_axis;
uniform float u_exposure;
uniform float u_bulb;
{LED_FETCH}
out vec3 v_color;

void main() {{
    float t = float(gl_VertexID >> 1);
    float side = float(gl_VertexID & 1) * 2.0 - 1.0;
    vec4 c0 = u_view_proj * vec4(a_base, 1.0);
    vec4 c1 = u_view_proj * vec4(a_base + a_dir, 1.0);
    vec2 d = (c1.xy / c1.w - c0.xy / c0.w) * u_viewport;
    float l = length(d);
    vec2 n = l > 1e-4 ? vec2(-d.y, d.x) / l : vec2(1.0, 0.0);
    vec4 c = mix(c0, c1, t);
    float width = max(u_min_px, a_width * u_px_per_unit / c.w);
    c.xy += n * side * width / u_viewport * c.w;
    gl_Position = c;

    vec3 p = a_base + a_dir * 0.5;
    vec3 outward = vec3(p.x - u_axis.x, 0.0, p.z - u_axis.z);
    vec3 radial = length(outward) > 1e-5 ? normalize(outward) : vec3(0.0, 0.0, 1.0);
    vec3 normal = normalize(radial * 0.8 + normalize(a_dir) * 0.5 + vec3(0.0, 0.35, 0.0));
    vec3 nv = normalize(mat3(u_view) * normal);
    vec3 moon_dir = normalize(vec3(-0.45, 0.55, 0.75));
    float lambert = clamp(dot(nv, moon_dir), 0.0, 1.0);
    float spec = pow(clamp(dot(nv, normalize(moon_dir + vec3(0.0, 0.0, 1.0))), 0.0, 1.0), 12.0);
    // The far side of the tree is in its own shadow.
    float facing = smoothstep(-0.8, 0.5, (mat3(u_view) * radial).z);
    float ao = a_albedo.a;
    vec3 bulb = (led(a_leds.x) * a_weights.x + led(a_leds.y) * a_weights.y
        + led(a_leds.z) * a_weights.z) * u_bulb;
    vec3 moon = vec3(0.45, 0.55, 0.85);
    vec3 light = (0.05 * moon + 0.2 * moon * lambert + 0.2 * spec * moon) * ao * (0.3 + 0.7 * facing)
        + bulb * (0.15 + 0.85 * pow(ao, 1.5));
    vec3 color = a_albedo.rgb / 3.0 * light * u_exposure + bulb * spec * 0.05;
    if (a_leds.w == 1u) {{
        color = vec3(0.69, 0.75, 0.87) * (0.3 + 0.7 * lambert) * (0.25 + 0.75 * facing) * 0.75
            + bulb * 0.3;
    }}
    v_color = color;
}}
"#
    )
}

pub fn color_fs() -> String {
    format!(
        r#"#version 300 es
precision highp float;
in vec3 v_color;
{DITHER}
out vec4 o_color;
void main() {{
    o_color = vec4(dither(v_color, 12.0), 1.0);
}}
"#
    )
}

pub fn lights_vs() -> String {
    format!(
        r#"#version 300 es
precision highp float;
precision highp int;
layout(location = 0) in vec3 a_position;
uniform mat4 u_view_proj;
uniform vec2 u_viewport;
{LED_FETCH}
flat out vec3 v_hue;
flat out float v_strength;
flat out vec2 v_center;

// Half the size of a light's quad, pixels: the cluster reaches three pixels from its centre.
const float HALF = 4.0;

void main() {{
    vec3 color = led(uint(gl_InstanceID));
    float m = max(color.r, max(color.g, color.b));
    if (m < 0.02) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    vec2 corner = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)) * 2.0 - 1.0;
    vec4 c = u_view_proj * vec4(a_position, 1.0);
    v_center = floor((c.xy / c.w * 0.5 + 0.5) * u_viewport);
    // Not hidden by the twig it sits on.
    c.z -= 0.004 * c.w;
    c.xy += corner * HALF * 2.0 / u_viewport * c.w;
    gl_Position = c;
    v_hue = color / m;
    v_strength = min(1.0, (0.25 + m) * 1.1);
}}
"#
    )
}

/// A light as a cluster of pixels: a 3×3 core with a white highlight, a seven-pixel cross and a
/// faint 5×5 square around it.
pub const LIGHTS_FS: &str = r#"#version 300 es
precision highp float;
flat in vec3 v_hue;
flat in float v_strength;
flat in vec2 v_center;
out vec4 o_color;
void main() {
    ivec2 d = ivec2(floor(gl_FragCoord.xy) - v_center);
    int ax = abs(d.x);
    int ay = abs(d.y);
    vec3 color = v_hue;
    float a;
    if (ax <= 1 && ay <= 1) {
        a = 1.0;
        if (d.x == -1 && d.y == 1 && v_strength > 0.6) color = vec3(1.0);
    } else if ((ay == 0 && ax <= 3) || (ax == 0 && ay <= 3)) {
        a = 0.55;
    } else if (ax <= 2 && ay <= 2) {
        a = 0.3;
    } else {
        discard;
    }
    o_color = vec4(color * a * v_strength, 1.0);
}
"#;

pub const SNOW_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec4 a_flake;   // x, y, z in the box (0..1), phase
uniform mat4 u_view_proj;
uniform vec3 u_box_min;
uniform vec3 u_box_size;
uniform float u_time;
uniform float u_px;   // size of a flake, pixels at w = 1
out float v_alpha;
void main() {
    float speed = 0.05 + 0.06 * fract(a_flake.w * 7.0);
    float y = fract(a_flake.y - u_time * speed);
    float sway = sin(u_time * 0.8 + a_flake.w * 6.283) * 0.015;
    vec3 p = u_box_min + vec3(a_flake.x + sway, y, a_flake.z) * u_box_size;
    vec4 c = u_view_proj * vec4(p, 1.0);
    gl_Position = c;
    // One or two pixels: square flakes.
    gl_PointSize = clamp(floor(u_px * (0.6 + fract(a_flake.w * 13.0) * 1.6) / c.w), 1.0, 2.0);
    v_alpha = (0.35 + 0.45 * fract(a_flake.w * 3.0)) * smoothstep(0.0, 0.08, y) * smoothstep(1.0, 0.9, y);
}
"#;

pub const SNOW_FS: &str = r#"#version 300 es
precision highp float;
in float v_alpha;
out vec4 o_color;
void main() {
    float a = v_alpha > 0.55 ? 1.0 : 0.6;
    o_color = vec4(vec3(1.0) * a, a);
}
"#;
