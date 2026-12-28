struct BlurParams {
    texel_size: vec2<f32>,
    offset: f32,
    srgb_encode: f32,
};

@group(0) @binding(0)
var<uniform> params: BlurParams;

@group(0) @binding(1)
var src_tex: texture_2d<f32>;

@group(0) @binding(2)
var src_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) idx: u32) -> VertexOut {
    // Fullscreen triangle covering [-1, 1] NDC without a vertex buffer.
    var pos = vec2<f32>(-1.0, -1.0);
    var uv = vec2<f32>(0.0, 1.0);
    switch (idx) {
        case 0u: {
            pos = vec2<f32>(-1.0, -1.0);
            uv = vec2<f32>(0.0, 1.0);
        }
        case 1u: {
            pos = vec2<f32>(3.0, -1.0);
            uv = vec2<f32>(2.0, 1.0);
        }
        default: {
            pos = vec2<f32>(-1.0, 3.0);
            uv = vec2<f32>(0.0, -1.0);
        }
    }
    var out: VertexOut;
    out.position = vec4<f32>(pos, 0.0, 1.0);
    out.uv = uv;
    return out;
}

/// 5-tap Dual Kawase downsample (SIGGRAPH 2015).
@fragment
fn fs_downsample(in: VertexOut) -> @location(0) vec4<f32> {
    let hp = params.texel_size * params.offset;
    var sum = textureSample(src_tex, src_sampler, in.uv) * 4.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, -hp.y));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(hp.x, -hp.y));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, hp.y));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(hp.x, hp.y));
    return sum / 8.0;
}

/// 8-tap Dual Kawase upsample for smooth wide Gaussian approximation.
@fragment
fn fs_upsample(in: VertexOut) -> @location(0) vec4<f32> {
    let hp = params.texel_size * params.offset;
    var sum = textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x * 2.0, 0.0));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, hp.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(0.0, hp.y * 2.0));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(hp.x, hp.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(hp.x * 2.0, 0.0));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(hp.x, -hp.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(0.0, -hp.y * 2.0));
    sum += textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-hp.x, -hp.y)) * 2.0;
    return sum / 12.0;
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let clamped = clamp(c, 0.0, 1.0);
    if (clamped <= 0.0031308) {
        return clamped * 12.92;
    }
    return 1.055 * pow(clamped, 1.0 / 2.4) - 0.055;
}

/// Final blit from linear offscreen scene texture to swapchain surface.
@fragment
fn fs_blit(in: VertexOut) -> @location(0) vec4<f32> {
    let c = textureSample(src_tex, src_sampler, in.uv);
    if (params.srgb_encode > 0.5) {
        return vec4<f32>(
            linear_to_srgb_ch(c.r),
            linear_to_srgb_ch(c.g),
            linear_to_srgb_ch(c.b),
            1.0,
        );
    }
    return vec4<f32>(c.rgb, 1.0);
}
