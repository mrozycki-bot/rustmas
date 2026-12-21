//! GLSL ES 3.00 shaders of the draw passes.

/// Reads the colour of a light from the light texture (one texel per light).
const LED_FETCH: &str = r#"
uniform sampler2D u_leds;
uniform int u_led_width;
vec3 led(uint i) {
    int index = int(i);
    return texelFetch(u_leds, ivec2(index % u_led_width, index / u_led_width), 0).rgb;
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

pub const BACKGROUND_FS: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_sky;
uniform vec2 u_size;      // canvas, pixels
uniform float u_ground;   // the ground's edge under the tree, pixels from the top
uniform vec2 u_tree;      // centre of the tree, pixels from the top left
uniform float u_tree_px;  // height of the tree, pixels
uniform vec3 u_average;   // average colour of the lights
out vec4 o_color;

void main() {
    vec2 uv = vec2(v_uv.x, 1.0 - v_uv.y);
    vec2 px = uv * u_size;
    vec3 color = texture(u_sky, uv).rgb;
    float h = u_size.y;
    float u = uv.x;
    float edge = u_ground + sin(u * 11.0) * h * 0.008 + sin(u * 27.0 + 1.0) * h * 0.004
        + pow(u - 0.5, 2.0) * h * 0.05;
    float ground = smoothstep(edge - 1.0, edge + 1.0, px.y);
    float t = clamp((px.y - edge + 10.0) / max(1.0, h - edge + 10.0), 0.0, 1.0);
    vec3 snow = t < 0.18
        ? mix(vec3(0.663, 0.722, 0.871), vec3(0.420, 0.478, 0.659), t / 0.18)
        : mix(vec3(0.420, 0.478, 0.659), vec3(0.102, 0.129, 0.275), (t - 0.18) / 0.82);
    color = mix(color, snow, ground);

    vec3 glow = min(vec3(1.0), u_average * 1.6);
    // A pool of the lights' colour on the snow under the tree.
    vec2 q = (px - vec2(u_tree.x, u_ground + h * 0.03)) / vec2(u_tree_px * 0.7, u_tree_px * 0.7 * 0.32);
    color += glow * 0.55 * max(0.0, 1.0 - length(q)) * ground;
    // A faint halo behind the tree.
    float r = length(px - u_tree) / (u_tree_px * 0.92);
    color += glow * 0.16 * max(0.0, 1.0 - r);
    o_color = vec4(color, 1.0);
}
"#;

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

pub const COLOR_FS: &str = r#"#version 300 es
precision highp float;
in vec3 v_color;
out vec4 o_color;
void main() {
    o_color = vec4(v_color, 1.0);
}
"#;

pub fn lights_vs() -> String {
    format!(
        r#"#version 300 es
precision highp float;
precision highp int;
layout(location = 0) in vec3 a_position;
uniform mat4 u_view_proj;
uniform vec2 u_viewport;
uniform float u_px_per_unit;
uniform float u_min_px;
uniform float u_radius;   // world units
uniform float u_scale;
{LED_FETCH}
out vec3 v_hue;
out float v_strength;
out vec2 v_uv;

void main() {{
    vec3 color = led(uint(gl_InstanceID));
    float m = max(color.r, max(color.g, color.b));
    if (m < 0.02) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    vec2 corner = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)) * 2.0 - 1.0;
    vec4 c = u_view_proj * vec4(a_position, 1.0);
    float radius = max(u_min_px, u_radius * u_px_per_unit / c.w) * u_scale;
    // Not hidden by the twig it sits on.
    c.z -= 0.004 * c.w;
    c.xy += corner * radius * 2.0 / u_viewport * c.w;
    gl_Position = c;
    v_hue = color / m;
    v_strength = min(1.0, m);
    v_uv = corner;
}}
"#
    )
}

pub const LIGHTS_FS: &str = r#"#version 300 es
precision highp float;
in vec3 v_hue;
in float v_strength;
in vec2 v_uv;
uniform float u_alpha;
out vec4 o_color;
void main() {
    float r = length(v_uv);
    if (r > 1.0) discard;
    vec3 core = mix(vec3(1.0), v_hue, 0.35);
    float core_a = 1.0 - smoothstep(0.05, 0.17, r);
    float halo = 0.85 * exp(-r * r * 22.0) + 0.22 * exp(-r * r * 6.0) + 0.06 * (1.0 - r);
    vec3 color = core * core_a + v_hue * halo * (1.0 - core_a);
    o_color = vec4(color * v_strength * u_alpha, 1.0);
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
    gl_PointSize = clamp(u_px * (0.6 + fract(a_flake.w * 13.0) * 1.6) / c.w, 1.0, 8.0);
    v_alpha = (0.35 + 0.45 * fract(a_flake.w * 3.0)) * smoothstep(0.0, 0.08, y) * smoothstep(1.0, 0.9, y);
}
"#;

pub const SNOW_FS: &str = r#"#version 300 es
precision highp float;
in float v_alpha;
out vec4 o_color;
void main() {
    float a = (1.0 - smoothstep(0.35, 1.0, length(gl_PointCoord * 2.0 - 1.0))) * v_alpha;
    o_color = vec4(vec3(0.9, 0.93, 1.0) * a, a);
}
"#;
