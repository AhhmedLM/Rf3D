struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    // Fullscreen triangle covering [-1, 1] x [-1, 1]
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let p = positions[vid];
    var out: VsOut;
    out.clip_pos = vec4<f32>(p, 0.9999, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Subtle dark studio gradient + radial vignette
    let top_col = vec3<f32>(0.118, 0.141, 0.196);    // #1E2432
    let bot_col = vec3<f32>(0.063, 0.075, 0.102);    // #10131A
    let mid_col = vec3<f32>(0.145, 0.172, 0.235);
    let g = mix(top_col, bot_col, smoothstep(0.0, 1.0, in.uv.y));
    let d = length((in.uv - vec2<f32>(0.5, 0.44)) * vec2<f32>(1.15, 1.0));
    let glow = exp(-d * d * 3.2) * 0.35;
    let col = mix(g, mid_col, glow);
    return vec4<f32>(col, 1.0);
}
