struct CameraUniform {
    view_proj: mat4x4<f32>,
    eye_pos: vec4<f32>,
    /// x = viewport_mode (0: Material Preview HDRI, 1: Full Preview single light)
    /// y = light_intensity, z = ambient_fill, w = time
    mode_params: vec4<f32>,
    /// xyz = normalized direction TO light, w = unused
    light_dir: vec4<f32>,
    /// rgb = light color, w = unused
    light_color: vec4<f32>,
};

struct ObjectUniform {
    model: mat4x4<f32>,
    normal_mat: mat4x4<f32>,
    albedo_factor: vec4<f32>,
    /// x = roughness, y = metallic, z = normal_strength, w = selected_tint (0/1)
    pbr_params: vec4<f32>,
    /// xy = uv_scale, zw = uv_offset
    uv_xform: vec4<f32>,
    /// x = has_albedo, y = has_roughness, z = has_metallic, w = has_normal
    tex_flags: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> cam: CameraUniform;

@group(1) @binding(0)
var<uniform> obj: ObjectUniform;
@group(1) @binding(1)
var tex_sampler: sampler;
@group(1) @binding(2)
var albedo_tex: texture_2d<f32>;
@group(1) @binding(3)
var roughness_tex: texture_2d<f32>;
@group(1) @binding(4)
var metallic_tex: texture_2d<f32>;
@group(1) @binding(5)
var normal_tex: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_n: vec3<f32>,
    @location(2) world_t: vec4<f32>,
    @location(3) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    out.clip_pos = cam.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_n = normalize((obj.normal_mat * vec4<f32>(in.normal, 0.0)).xyz);
    let t_dir = (obj.model * vec4<f32>(in.tangent.xyz, 0.0)).xyz;
    out.world_t = vec4<f32>(t_dir, in.tangent.w);
    out.uv = in.uv * obj.uv_xform.xy + obj.uv_xform.zw;
    return out;
}

const PI: f32 = 3.14159265359;

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 0.0001);
}

fn geometry_schlick_ggx(n_dot_v: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) * 0.125;
    return n_dot_v / max(n_dot_v * (1.0 - k) + k, 0.0001);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    return geometry_schlick_ggx(n_dot_v, roughness) * geometry_schlick_ggx(n_dot_l, roughness);
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn eval_dir_light(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, radiance: vec3<f32>, albedo: vec3<f32>, roughness: f32, metallic: f32, f0: vec3<f32>) -> vec3<f32> {
    let n_dot_l = max(dot(n, l), 0.0);
    let n_dot_v = max(dot(n, v), 0.001);
    if (n_dot_l <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = normalize(v + l);
    let n_dot_h = max(dot(n, h), 0.0);
    let h_dot_v = max(dot(h, v), 0.0);

    let ndf = distribution_ggx(n_dot_h, roughness);
    let g = geometry_smith(n_dot_v, n_dot_l, roughness);
    let f = fresnel_schlick(h_dot_v, f0);

    let spec = (ndf * g * f) / max(4.0 * n_dot_v * n_dot_l, 0.0001);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    return (kd * albedo / PI + spec) * radiance * n_dot_l;
}

/// Lightweight procedural studio HDRI/IBL approximation for fast Mali-G68 Material Preview.
fn sample_studio_hdri(dir: vec3<f32>) -> vec3<f32> {
    let y = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    let ground = vec3<f32>(0.11, 0.12, 0.14);
    let horizon = vec3<f32>(0.42, 0.46, 0.52);
    let sky = vec3<f32>(0.70, 0.78, 0.90);
    var col = mix(ground, horizon, smoothstep(0.0, 0.48, y));
    col = mix(col, sky, smoothstep(0.48, 1.0, y));
    // Studio softbox highlights
    let box1 = pow(max(dot(dir, normalize(vec3<f32>(0.6, 0.7, 0.5))), 0.0), 18.0);
    let box2 = pow(max(dot(dir, normalize(vec3<f32>(-0.7, 0.4, -0.5))), 0.0), 12.0);
    col += vec3<f32>(1.6, 1.5, 1.35) * box1;
    col += vec3<f32>(0.65, 0.80, 1.05) * box2;
    return col;
}

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var albedo = obj.albedo_factor.rgb;
    if (obj.tex_flags.x > 0.5) {
        let s = textureSample(albedo_tex, tex_sampler, in.uv);
        albedo = albedo * s.rgb;
    }

    var roughness = obj.pbr_params.x;
    if (obj.tex_flags.y > 0.5) {
        roughness = roughness * textureSample(roughness_tex, tex_sampler, in.uv).r;
    }
    roughness = clamp(roughness, 0.04, 1.0);

    var metallic = obj.pbr_params.y;
    if (obj.tex_flags.z > 0.5) {
        metallic = metallic * textureSample(metallic_tex, tex_sampler, in.uv).r;
    }
    metallic = clamp(metallic, 0.0, 1.0);

    var n = normalize(in.world_n);
    if (obj.tex_flags.w > 0.5) {
        let t_len = length(in.world_t.xyz);
        if (t_len > 0.001) {
            let t = normalize(in.world_t.xyz - n * dot(n, in.world_t.xyz));
            let b = cross(n, t) * in.world_t.w;
            var nm = textureSample(normal_tex, tex_sampler, in.uv).xyz * 2.0 - vec3<f32>(1.0);
            nm.x *= obj.pbr_params.z;
            nm.y *= obj.pbr_params.z;
            n = normalize(t * nm.x + b * nm.y + n * nm.z);
        }
    }

    let v = normalize(cam.eye_pos.xyz - in.world_pos);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let n_dot_v = max(dot(n, v), 0.001);

    var color = vec3<f32>(0.0);
    if (cam.mode_params.x < 0.5) {
        // Material Preview (default): lightweight studio HDRI + 3-point soft lights
        let r = reflect(-v, n);
        let irr = sample_studio_hdri(n) * 0.55;
        let prefilter = mix(sample_studio_hdri(r), sample_studio_hdri(n), roughness * roughness);
        let fresnel_ibl = fresnel_schlick(n_dot_v, f0);
        let kd = (vec3<f32>(1.0) - fresnel_ibl) * (1.0 - metallic);
        let spec_ibl = prefilter * fresnel_ibl * (1.0 - roughness * 0.65);
        color += kd * albedo * irr + spec_ibl;

        color += eval_dir_light(n, v, normalize(vec3<f32>(0.65, 0.72, 0.55)), vec3<f32>(1.45, 1.40, 1.32), albedo, roughness, metallic, f0);
        color += eval_dir_light(n, v, normalize(vec3<f32>(-0.70, 0.35, -0.50)), vec3<f32>(0.45, 0.56, 0.78), albedo, roughness, metallic, f0);
    } else {
        // Full Preview: single controllable directional light + subtle ambient fill
        let l = normalize(cam.light_dir.xyz);
        let rad = cam.light_color.rgb * cam.mode_params.y;
        color += eval_dir_light(n, v, l, rad, albedo, roughness, metallic, f0);
        let amb = cam.mode_params.z;
        let kd = vec3<f32>(1.0) - f0 * (1.0 - roughness);
        color += kd * (1.0 - metallic) * albedo * amb + f0 * sample_studio_hdri(reflect(-v, n)) * amb * 0.5;
    }

    // Subtle rim indicator on selected object so users always see active part clearly.
    if (obj.pbr_params.w > 0.5) {
        let rim = pow(1.0 - n_dot_v, 3.0);
        color += vec3<f32>(0.96, 0.62, 0.14) * rim * 0.28;
    }

    let mapped = aces_tonemap(color);
    return vec4<f32>(mapped, obj.albedo_factor.a);
}
