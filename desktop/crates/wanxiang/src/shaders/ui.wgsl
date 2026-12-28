struct Globals {
    viewport: vec2<f32>,
    srgb_output: f32,
    _pad: f32,
};

@group(0) @binding(0)
var<uniform> globals: Globals;

@group(0) @binding(1)
var atlas_tex: texture_2d<f32>;

@group(0) @binding(2)
var atlas_sampler: sampler;

struct InstanceInput {
    @location(0) pos_size: vec4<f32>,
    @location(1) uv_rect: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) clip_rect: vec4<f32>,
    @location(5) params: vec4<f32>, // [corner_radius/half_thick, border_width/grad_dir, kind, extra(blur)]
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) screen_pos: vec2<f32>,
    @location(1) local_pos: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) color: vec4<f32>,
    @location(5) border_color: vec4<f32>,
    @location(6) clip_rect: vec4<f32>,
    @location(7) params: vec4<f32>,
    @location(8) line_pts: vec4<f32>,
};

fn srgb_channel_to_linear(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(rgb: vec3<f32>) -> vec3<f32> {
    if (globals.srgb_output < 0.5) {
        return rgb;
    }
    return vec3<f32>(
        srgb_channel_to_linear(rgb.r),
        srgb_channel_to_linear(rgb.g),
        srgb_channel_to_linear(rgb.b),
    );
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    inst: InstanceInput,
) -> VertexOutput {
    var corner = vec2<f32>(0.0, 0.0);
    switch (vertex_index) {
        case 0u: { corner = vec2<f32>(0.0, 0.0); }
        case 1u: { corner = vec2<f32>(1.0, 0.0); }
        case 2u: { corner = vec2<f32>(1.0, 1.0); }
        case 3u: { corner = vec2<f32>(0.0, 0.0); }
        case 4u: { corner = vec2<f32>(1.0, 1.0); }
        default: { corner = vec2<f32>(0.0, 1.0); }
    }

    let pos = inst.pos_size.xy;
    let size = inst.pos_size.zw;
    let local_pos = corner * size;
    let screen_pos = pos + local_pos;

    let ndc_x = (screen_pos.x / max(globals.viewport.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (screen_pos.y / max(globals.viewport.y, 1.0)) * 2.0;

    let uv = mix(inst.uv_rect.xy, inst.uv_rect.zw, corner);

    var out: VertexOutput;
    out.clip_position = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.screen_pos = screen_pos;
    out.local_pos = local_pos;
    out.size = size;
    out.uv = uv;
    out.color = inst.color;
    out.border_color = inst.border_color;
    out.clip_rect = inst.clip_rect;
    out.params = inst.params;
    out.line_pts = inst.uv_rect;
    return out;
}

fn rounded_box_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Always sample atlas in uniform control flow to satisfy WGSL validation.
    let atlas_sample = textureSample(atlas_tex, atlas_sampler, in.uv);

    if (
        in.screen_pos.x < in.clip_rect.x ||
        in.screen_pos.y < in.clip_rect.y ||
        in.screen_pos.x > in.clip_rect.z ||
        in.screen_pos.y > in.clip_rect.w
    ) {
        discard;
    }

    let kind = in.params.z;
    let color_rgb = srgb_to_linear(in.color.rgb);

    // Kind 1: Alpha-masked text glyph.
    if (kind > 0.5 && kind < 1.5) {
        let a = in.color.a * atlas_sample.a;
        if (a <= 0.001) {
            discard;
        }
        return vec4<f32>(color_rgb * a, a);
    }

    // Kind 2: Full-color emoji/image glyph.
    if (kind >= 1.5 && kind < 2.5) {
        let a = atlas_sample.a * in.color.a;
        if (a <= 0.001) {
            discard;
        }
        let tex_rgb = srgb_to_linear(atlas_sample.rgb);
        return vec4<f32>(tex_rgb * a, a);
    }

    // Kind 5: Anti-aliased SDF capsule line segment.
    if (kind >= 4.5) {
        let a = in.line_pts.xy;
        let b = in.line_pts.zw;
        let pa = in.screen_pos - a;
        let ba = b - a;
        let denom = max(dot(ba, ba), 0.0001);
        let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
        let half_w = max(in.params.x, 0.5);
        let dist = length(pa - ba * h) - half_w;
        let alpha = smoothstep(0.6, -0.6, dist) * in.color.a;
        if (alpha <= 0.001) {
            discard;
        }
        return vec4<f32>(color_rgb * alpha, alpha);
    }

    let half_size = in.size * 0.5;
    let p = in.local_pos - half_size;
    let corner_radius = in.params.x;

    // Kind 3: Soft elevation shadow.
    if (kind >= 2.5 && kind < 3.5) {
        let blur = max(in.params.w, 1.0);
        let inner_half = max(half_size - vec2<f32>(blur, blur), vec2<f32>(0.0, 0.0));
        let dist = rounded_box_sdf(p, inner_half, corner_radius);
        let shadow_alpha = (1.0 - smoothstep(-blur * 0.5, blur, dist)) * in.color.a;
        if (shadow_alpha <= 0.001) {
            discard;
        }
        return vec4<f32>(color_rgb * shadow_alpha, shadow_alpha);
    }

    // Kind 4: Rounded linear gradient box (color -> border_color).
    if (kind >= 3.5 && kind < 4.5) {
        let dist = rounded_box_sdf(p, half_size, corner_radius);
        let outer_alpha = smoothstep(0.5, -0.5, dist);
        if (outer_alpha <= 0.001) {
            discard;
        }
        let norm = in.local_pos / max(in.size, vec2<f32>(1.0, 1.0));
        let dir = in.params.y;
        var t = norm.y;
        if (dir > 0.5 && dir < 1.5) {
            t = norm.x;
        } else if (dir >= 1.5) {
            t = (norm.x + norm.y) * 0.5;
        }
        t = clamp(t, 0.0, 1.0);
        let end_rgb = srgb_to_linear(in.border_color.rgb);
        let grad_rgb = mix(color_rgb, end_rgb, t);
        let grad_a = mix(in.color.a, in.border_color.a, t) * outer_alpha;
        return vec4<f32>(grad_rgb * grad_a, grad_a);
    }

    // Kind 0: Rounded rectangle with optional crisp border.
    let border_width = in.params.y;
    let dist = rounded_box_sdf(p, half_size, corner_radius);
    let outer_alpha = smoothstep(0.5, -0.5, dist);
    if (outer_alpha <= 0.001) {
        discard;
    }

    let fill_pm = vec4<f32>(color_rgb * in.color.a, in.color.a);

    if (border_width > 0.0 && in.border_color.a > 0.0) {
        let inner_alpha = smoothstep(0.5, -0.5, dist + border_width);
        let border_factor = clamp(1.0 - inner_alpha, 0.0, 1.0);
        let border_rgb = srgb_to_linear(in.border_color.rgb);
        let border_pm = vec4<f32>(border_rgb * in.border_color.a, in.border_color.a);
        let b = border_pm * border_factor;
        let combined = b + fill_pm * (1.0 - b.a);
        return combined * outer_alpha;
    }

    return fill_pm * outer_alpha;
}
