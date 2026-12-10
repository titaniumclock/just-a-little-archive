struct VertexInput {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@group(0) @binding(0)
var atlas_tex: texture_2d<f32>;

@group(0) @binding(1)
var atlas_sampler: sampler;

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_pos = vec4<f32>(in.pos, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // WebGL2 requires texture sampling in uniform control flow prior to discard.
    let tex = textureSample(atlas_tex, atlas_sampler, in.uv);
    let out_rgb = clamp(tex.rgb * in.color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let out_a = clamp(tex.a * in.color.a, 0.0, 1.0);
    if (out_a < 0.01) {
        discard;
    }
    return vec4<f32>(out_rgb, out_a);
}
