struct GlassGlobals {
    viewport: vec2<f32>,
    srgb_output: f32,
    _pad: f32,
};

@group(0) @binding(0)
var<uniform> globals: GlassGlobals;

@group(0) @binding(1)
var sharp_tex: texture_2d<f32>;

@group(0) @binding(2)
var blur_tex: texture_2d<f32>;

@group(0) @binding(3)
var tex_sampler: sampler;

struct GlassInstance {
    @location(0) pos_size: vec4<f32>,      // [x, y, w, h] physical px
    @location(1) tint_color: vec4<f32>,    // sRGB RGBA
    @location(2) border_color: vec4<f32>,  // sRGB RGBA
    @location(3) clip_rect: vec4<f32>,     // [min_x, min_y, max_x, max_y] physical px
    @location(4) params0: vec4<f32>,       // [corner_radius, refraction, chromatic_px, specular]
    @location(5) params1: vec4<f32>,       // [blur_mix, noise_strength, border_width, material_kind]
    @location(6) light_params: vec4<f32>,  // [pointer_x, pointer_y, squircle_n, opacity]
};

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) screen_pos: vec2<f32>,
    @location(1) local_pos: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) tint_color: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) clip_rect: vec4<f32>,
    @location(6) params0: vec4<f32>,
    @location(7) params1: vec4<f32>,
    @location(8) light_params: vec4<f32>,
};

fn srgb_ch(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(rgb: vec3<f32>) -> vec3<f32> {
    if (globals.srgb_output < 0.5) {
        return rgb;
    }
    return vec3<f32>(srgb_ch(rgb.r), srgb_ch(rgb.g), srgb_ch(rgb.b));
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32, inst: GlassInstance) -> VertexOut {
    var corner = vec2<f32>(0.0, 0.0);
    switch (idx) {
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

    var out: VertexOut;
    out.clip_position = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.screen_pos = screen_pos;
    out.local_pos = local_pos;
    out.size = size;
    out.tint_color = inst.tint_color;
    out.border_color = inst.border_color;
    out.clip_rect = inst.clip_rect;
    out.params0 = inst.params0;
    out.params1 = inst.params1;
    out.light_params = inst.light_params;
    return out;
}

/// Smooth continuous-curvature rounded box SDF (Apple squircle feel when radius is large).
fn smooth_box_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    // Slight superellipse corner softening (p-norm = 2.4) for G2 continuous corners.
    let pos_q = max(q, vec2<f32>(0.0, 0.0));
    let corner_dist = pow(pow(pos_q.x, 2.4) + pow(pos_q.y, 2.4), 1.0 / 2.4);
    return corner_dist + min(max(q.x, q.y), 0.0) - r;
}

fn hash_noise(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123) - 0.5;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let vp = max(globals.viewport, vec2<f32>(1.0, 1.0));
    let half_size = max(in.size * 0.5, vec2<f32>(1.0, 1.0));
    let p = in.local_pos - half_size;
    let radius = in.params0.x;
    let refraction = in.params0.y;
    let chromatic_px = in.params0.z;
    let specular_strength = in.params0.w;
    let blur_mix = in.params1.x;
    let noise_strength = in.params1.y;
    let border_width = in.params1.z;
    let material_kind = in.params1.w; // 0=LiquidGlass, 1=Acrylic, 2=Mica, 3=Frosted
    let opacity = clamp(in.light_params.w, 0.0, 1.0);

    let dist = smooth_box_sdf(p, half_size, radius);

    // Compute analytical rim bevel & surface normal gradient for physical glass lensing.
    let bevel = clamp(min(half_size.x, half_size.y) * 0.36, 10.0, 30.0);
    let rim_t = clamp(1.0 + dist / bevel, 0.0, 1.0); // 0 in interior, 1 at outer rim
    let lens_curve = rim_t * rim_t;

    // Approximate outward normal pointing from interior toward nearest edge.
    let norm_p = p / half_size;
    let grad_raw = sign(norm_p) * pow(abs(norm_p), vec2<f32>(2.5, 2.5));
    let grad_len = max(length(grad_raw), 0.0001);
    let edge_normal = grad_raw / grad_len;

    let base_uv = in.screen_pos / vp;
    let refract_px = edge_normal * (lens_curve * refraction * bevel);
    let refract_uv = clamp(base_uv - refract_px / vp, vec2<f32>(0.001, 0.001), vec2<f32>(0.999, 0.999));

    // Chromatic dispersion offsets along the rim normal (Liquid Glass prism effect).
    let ca_uv = (edge_normal * (chromatic_px * rim_t)) / vp;
    let uv_r = clamp(refract_uv + ca_uv, vec2<f32>(0.001, 0.001), vec2<f32>(0.999, 0.999));
    let uv_b = clamp(refract_uv - ca_uv, vec2<f32>(0.001, 0.001), vec2<f32>(0.999, 0.999));

    // Sample textures strictly in uniform control flow (before any discard/branch).
    let blur_r = textureSample(blur_tex, tex_sampler, uv_r).r;
    let blur_g = textureSample(blur_tex, tex_sampler, refract_uv).g;
    let blur_b = textureSample(blur_tex, tex_sampler, uv_b).b;
    let blur_rgb = vec3<f32>(blur_r, blur_g, blur_b);

    let sharp_r = textureSample(sharp_tex, tex_sampler, uv_r).r;
    let sharp_g = textureSample(sharp_tex, tex_sampler, refract_uv).g;
    let sharp_b = textureSample(sharp_tex, tex_sampler, uv_b).b;
    let sharp_rgb = vec3<f32>(sharp_r, sharp_g, sharp_b);

    if (
        in.screen_pos.x < in.clip_rect.x ||
        in.screen_pos.y < in.clip_rect.y ||
        in.screen_pos.x > in.clip_rect.z ||
        in.screen_pos.y > in.clip_rect.w
    ) {
        discard;
    }

    let outer_alpha = smoothstep(0.5, -0.5, dist) * opacity;
    if (outer_alpha <= 0.001) {
        discard;
    }

    // Liquid Glass keeps a slightly clearer refracted bevel rim over a softly frosted interior.
    var effective_blur_mix = blur_mix;
    if (material_kind < 0.5) {
        effective_blur_mix = clamp(blur_mix * (1.0 - rim_t * 0.45), 0.15, 1.0);
    }

    var backdrop = mix(sharp_rgb, blur_rgb, effective_blur_mix);

    // Subtle vibrancy saturation boost for Liquid Glass / Mica.
    if (material_kind < 0.5 || (material_kind >= 1.5 && material_kind < 2.5)) {
        let luma = dot(backdrop, vec3<f32>(0.2126, 0.7152, 0.0722));
        backdrop = mix(vec3<f32>(luma, luma, luma), backdrop, 1.18);
    }

    // Apply semantic glass tint.
    let tint_rgb = srgb_to_linear(in.tint_color.rgb);
    var rgb = mix(backdrop, tint_rgb, in.tint_color.a);

    // Subtle Fluent Acrylic procedural micro-grain to eliminate banding.
    if (noise_strength > 0.0001) {
        let n = hash_noise(floor(in.screen_pos));
        rgb = max(rgb + vec3<f32>(n * noise_strength), vec3<f32>(0.0, 0.0, 0.0));
    }

    // Physical specular rim highlight (top-left primary key light + subtle bottom-right bounce).
    if (specular_strength > 0.001) {
        let rim_band = smoothstep(0.45, 0.98, rim_t);
        let key_dir = normalize(vec2<f32>(-0.55, -0.84));
        let key_lit = max(dot(edge_normal, key_dir), 0.0);
        let bounce_lit = max(dot(edge_normal, -key_dir), 0.0) * 0.35;
        let top_sheen = smoothstep(0.3, -0.9, norm_p.y) * 0.06;

        // Interactive pointer-reactive specular sheen (Fluent Reveal / Tahoe Liquid Glass).
        var pointer_sheen = 0.0;
        if (in.light_params.x >= 0.0 && in.light_params.y >= 0.0) {
            let d_ptr = length(in.screen_pos - in.light_params.xy);
            let glow = exp(-d_ptr / max(min(in.size.x, in.size.y) * 0.55, 80.0));
            pointer_sheen = glow * (0.10 + rim_band * 0.38);
        }

        let spec = (rim_band * (key_lit * 0.75 + bounce_lit) + top_sheen + pointer_sheen) * specular_strength;
        rgb = rgb + vec3<f32>(spec, spec, spec);
    }

    // Crisp inner specular / bevel border stroke.
    if (border_width > 0.0 && in.border_color.a > 0.0) {
        let inner_alpha = smoothstep(0.5, -0.5, dist + border_width);
        let border_factor = clamp(1.0 - inner_alpha, 0.0, 1.0);
        let border_rgb = srgb_to_linear(in.border_color.rgb);
        // Modulate border brightness so the top bevel catches extra light.
        let bevel_boost = 1.0 + clamp(-norm_p.y * 0.35, -0.2, 0.45);
        rgb = mix(rgb, border_rgb * bevel_boost, border_factor * in.border_color.a);
    }

    return vec4<f32>(rgb * outer_alpha, outer_alpha);
}
