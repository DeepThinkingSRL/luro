// Luro Engine v0.7 Unreal-Class AAA Shader Suite:
// - Automatic GPU Instancing via Instance Vertex Buffer (locations 4..9)
// - GPU Hardware Skeletal Skinning (64 bones uniform, vs_skinned_mesh + vs_skinned_shadow)
// - 3-Cascade 2048px Shadow Maps (CSM) + 12-tap Rotated Poisson PCF Soft Shadows
// - True 3D World-Space Procedural Skybox + Equirectangular HDRI Skybox & IBL (Rgba16Float)
// - Physically Based Rendering (Cook-Torrance GGX + Smith-GGX + Schlick Fresnel + Roughness IBL)
// - Up to 128 Dynamic Point Lights via GPU Storage Buffer + Animated Water + 3D Particles VFX
// - Hardware MSAA 4x Depth Resolve + 12-tap Rotated Depth-Buffer SSAO + HDR Bloom + FXAA + ACES Filmic

struct PointLight {
    pos_radius: vec4<f32>,      // xyz = world position, w = radius
    color_intensity: vec4<f32>, // rgb = color, w = intensity
    dir_inner: vec4<f32>,       // xyz = spot forward dir, w = cos(inner_cone)
    spot_params: vec4<f32>,     // x = cos(outer_cone), y = is_spot (1.0=spot, 0.0=point), zw = pad
};

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    light_view_proj_0: mat4x4<f32>,
    light_view_proj_1: mat4x4<f32>,
    light_view_proj_2: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient_color: vec4<f32>,
    // xyz = fog/horizon color, w = fog density
    fog_params: vec4<f32>,
    // xyz = zenith sky color, w = time in seconds
    sky_params: vec4<f32>,
    // x = point_light_count (up to 128), y = debug_mode (0=Lit,1=Unlit,2=Normals,3=Shadows,4=CSM,5=Wire), z = bloom_strength, w = shadow_enabled
    render_flags: vec4<f32>,
    // x = hdri_blend (0=procedural, 1=HDRI), y = hdri_exposure, z = ssao_strength, w = fxaa_enabled
    hdri_params: vec4<f32>,
    // x = cinematic shadow softness (0 keeps the legacy filter), y = shadow fade (1 - strength),
    // z = shadow bias multiplier minus 1 (0 keeps the legacy bias), w unused
    cine_params: vec4<f32>,
    // Cinema 41 rig: xyz = direction toward the light, w = enabled; colors are radiance.
    rig_fill: vec4<f32>,
    rig_fill_color: vec4<f32>,
    rig_rim: vec4<f32>,
    rig_rim_color: vec4<f32>,
    // rgb = ambient color * level, w = 1 + level (0 keeps the legacy ambient)
    rig_ambient: vec4<f32>,
    // Cinema 42 reflection pass: plane normal and offset; zero outside that pass.
    mirror_plane: vec4<f32>,
};

struct ShadowCascadeUniform {
    light_view_proj: mat4x4<f32>,
    time_params: vec4<f32>,
};

struct SkinUniforms {
    bones: array<mat4x4<f32>, 64>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(0) @binding(1)
var shadow_map: texture_depth_2d_array;

@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

@group(0) @binding(3)
var sky_hdri: texture_2d<f32>;

@group(0) @binding(4)
var sky_sampler: sampler;

@group(0) @binding(5)
var<storage, read> point_lights: array<PointLight>;

@group(1) @binding(0)
var base_tex: texture_2d<f32>;

@group(1) @binding(1)
var normal_tex: texture_2d<f32>;

@group(1) @binding(2)
var base_sampler: sampler;

@group(2) @binding(0)
var<uniform> skin: SkinUniforms;

struct InstanceIn {
    @location(4) model_c0: vec4<f32>,
    @location(5) model_c1: vec4<f32>,
    @location(6) model_c2: vec4<f32>,
    @location(7) model_c3: vec4<f32>,
    @location(8) base_color: vec4<f32>,
    // x = metallic, y = roughness, z = selected (0/1), w = surface_mode (0=Lit PBR, 1=Unlit 2D, 2=Emissive HDR, 3=Water, 4=Foliage Wind, 5=Terrain Splat)
    @location(9) material_flags: vec4<f32>,
};

const PI: f32 = 3.14159265359;

fn build_model_matrix(inst: InstanceIn) -> mat4x4<f32> {
    return mat4x4<f32>(inst.model_c0, inst.model_c1, inst.model_c2, inst.model_c3);
}

fn apply_foliage_wind(world: vec4<f32>, local_y: f32, origin_xz: vec2<f32>, t: f32) -> vec4<f32> {
    let h_mask = clamp((local_y - 0.35) / 2.2, 0.0, 1.0);
    let bend = h_mask * h_mask;
    let sway_x = sin(t * 1.85 + origin_xz.x * 0.45 + origin_xz.y * 0.38) * 0.14
        + sin(t * 3.9 + local_y * 1.4 + origin_xz.x * 0.9) * 0.045;
    let sway_z = cos(t * 1.55 + origin_xz.y * 0.52 - origin_xz.x * 0.25) * 0.095;
    return vec4<f32>(world.x + sway_x * bend, world.y, world.z + sway_z * bend, world.w);
}

fn compute_skin_matrix(joints: vec4<u32>, weights: vec4<f32>) -> mat4x4<f32> {
    let total = weights.x + weights.y + weights.z + weights.w;
    if (total < 1e-4) {
        return mat4x4<f32>(
            vec4<f32>(1.0, 0.0, 0.0, 0.0),
            vec4<f32>(0.0, 1.0, 0.0, 0.0),
            vec4<f32>(0.0, 0.0, 1.0, 0.0),
            vec4<f32>(0.0, 0.0, 0.0, 1.0),
        );
    }
    let w = weights / total;
    let j0 = min(joints.x, 63u);
    let j1 = min(joints.y, 63u);
    let j2 = min(joints.z, 63u);
    let j3 = min(joints.w, 63u);
    return skin.bones[j0] * w.x
        + skin.bones[j1] * w.y
        + skin.bones[j2] * w.z
        + skin.bones[j3] * w.w;
}

fn ign_noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

fn hash21(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    let d = dot(p3, p3.yzx + vec3<f32>(33.33));
    return fract((p3.x + p3.y) * d);
}

fn noise2d(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm_clouds(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.52;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    for (var i = 0; i < 4; i++) {
        val += amp * noise2d(p);
        p = rot * p * 2.04 + vec2<f32>(17.3, 9.2);
        amp *= 0.5;
    }
    return val;
}

fn dir_to_equirect_uv(dir: vec3<f32>) -> vec2<f32> {
    let d = normalize(dir);
    let u = atan2(d.x, d.z) / (2.0 * PI) + 0.5;
    let v = 0.5 - asin(clamp(d.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

// ============================================================================
// PASS 0: Instanced & GPU-Skinned 3-Cascade Directional Shadow Map Depth Pass
// ============================================================================

@group(0) @binding(0)
var<uniform> shadow_cascade: ShadowCascadeUniform;

struct ShadowIn {
    @location(0) position: vec3<f32>,
};

struct SkinnedShadowIn {
    @location(0) position: vec3<f32>,
    @location(10) joints: vec4<u32>,
    @location(11) weights: vec4<f32>,
};

@vertex
fn vs_shadow(in: ShadowIn, inst: InstanceIn) -> @builtin(position) vec4<f32> {
    let model = build_model_matrix(inst);
    var world = model * vec4<f32>(in.position, 1.0);
    let surface_mode = inst.material_flags.w;
    if (surface_mode > 3.5 && surface_mode < 4.5) {
        let origin_xz = vec2<f32>(model[3][0], model[3][2]);
        world = apply_foliage_wind(world, in.position.y, origin_xz, shadow_cascade.time_params.x);
    }
    return shadow_cascade.light_view_proj * world;
}

@vertex
fn vs_skinned_shadow(in: SkinnedShadowIn, inst: InstanceIn) -> @builtin(position) vec4<f32> {
    let model = build_model_matrix(inst);
    let skin_m = compute_skin_matrix(in.joints, in.weights);
    let world = model * (skin_m * vec4<f32>(in.position, 1.0));
    return shadow_cascade.light_view_proj * world;
}

// ============================================================================
// PASS 1A: True 3D Physical Skybox + Volumetric FBM Clouds + Equirect HDRI
// ============================================================================

struct SkyOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) idx: u32) -> SkyOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var out: SkyOut;
    let p = pos[idx];
    out.clip_position = vec4<f32>(p, 0.9999, 1.0);
    out.ndc = p;
    return out;
}

fn evaluate_procedural_sky(dir: vec3<f32>, include_clouds: bool) -> vec3<f32> {
    let horizon = frame.fog_params.rgb;
    let zenith = frame.sky_params.rgb;
    let sun_dir = normalize(-frame.light_dir.xyz);
    let ground_base = frame.ambient_color.rgb * 0.52 + vec3<f32>(0.03, 0.04, 0.055);
    let night_factor = clamp(1.0 - (zenith.r + zenith.g + zenith.b) * 1.45, 0.0, 1.0);

    if (dir.y >= 0.0) {
        let elev = pow(clamp(dir.y, 0.0, 1.0), 0.52);
        var sky = mix(horizon, zenith, elev);

        let horizon_band = exp(-dir.y * 5.8);
        let sun_dot = max(dot(dir, sun_dir), 0.0);
        let sunset_warm = frame.light_color.rgb * (0.20 + 0.45 * pow(sun_dot, 3.0)) * horizon_band;
        sky += sunset_warm * (1.0 - night_factor * 0.65);

        let mie_halo = pow(sun_dot, 12.0) * 0.36 + pow(sun_dot, 96.0) * 1.15;
        let sun_disc = smoothstep(0.9982, 0.9995, sun_dot) * 5.5;
        sky += frame.light_color.rgb * (mie_halo * 0.55 + sun_disc * (1.0 - night_factor * 0.85));

        if (include_clouds && dir.y > 0.025) {
            let t = frame.sky_params.w;
            let cloud_uv = dir.xz / (dir.y + 0.16) * 0.58 + vec2<f32>(t * 0.0085, t * 0.0035);
            let n1 = fbm_clouds(cloud_uv);
            let n2 = fbm_clouds(cloud_uv * 2.1 - vec2<f32>(t * 0.005, 0.0));
            let density = smoothstep(0.47, 0.78, n1 * 0.75 + n2 * 0.25);
            let horizon_fade = smoothstep(0.025, 0.24, dir.y);
            let cloud_alpha = density * horizon_fade * 0.72;

            let light_sample = fbm_clouds(cloud_uv + sun_dir.xz * 0.09);
            let self_shadow = clamp(1.0 - (light_sample - n1) * 2.2, 0.32, 1.0);
            let silver_lining = pow(sun_dot, 6.0) * 0.65;
            let cloud_lit = mix(horizon * 0.68, frame.light_color.rgb * 1.12 + vec3<f32>(0.22), self_shadow);
            let cloud_col = cloud_lit * (1.0 - night_factor * 0.78) + frame.light_color.rgb * silver_lining * (1.0 - night_factor);
            sky = mix(sky, cloud_col, cloud_alpha);
        }

        if (include_clouds && night_factor > 0.12 && dir.y > 0.05) {
            let star_uv = vec2<f32>(atan2(dir.z, dir.x), asin(clamp(dir.y, -1.0, 1.0))) * 72.0;
            let star_grid = floor(star_uv);
            let h = hash21(star_grid);
            if (h > 0.97) {
                let offset = fract(star_uv) - vec2<f32>(0.5);
                let falloff = exp(-dot(offset, offset) * 32.0);
                let twinkle = 0.55 + 0.45 * sin(frame.sky_params.w * 2.8 + h * 120.0);
                sky += vec3<f32>(0.84, 0.91, 1.0) * night_factor * elev * twinkle * falloff * 2.8;
            }
        }
        return sky;
    } else {
        let below = clamp(-dir.y * 2.6, 0.0, 1.0);
        return mix(horizon + frame.light_color.rgb * 0.20 * (1.0 - night_factor * 0.65), ground_base, below);
    }
}

fn evaluate_sky_radiance(dir: vec3<f32>, include_clouds: bool) -> vec3<f32> {
    let proc_sky = evaluate_procedural_sky(dir, include_clouds);
    let hdri_blend = clamp(frame.hdri_params.x, 0.0, 1.0);
    if (hdri_blend > 0.001) {
        let hdri_uv = dir_to_equirect_uv(dir);
        let hdri_col = textureSampleLevel(sky_hdri, sky_sampler, hdri_uv, 0.0).rgb * frame.hdri_params.y;
        return mix(proc_sky, hdri_col, hdri_blend);
    }
    return proc_sky;
}

fn sample_sky_ibl(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let crisp = evaluate_sky_radiance(dir, false);
    let hemi_up = frame.sky_params.rgb * 0.65 + frame.fog_params.rgb * 0.35;
    let hemi_down = frame.ambient_color.rgb * 0.60 + vec3<f32>(0.04, 0.05, 0.06);
    let diffuse_env = mix(hemi_down, hemi_up, clamp(dir.y * 0.5 + 0.5, 0.0, 1.0));
    let hdri_blend = clamp(frame.hdri_params.x, 0.0, 1.0);
    if (hdri_blend > 0.001) {
        // Multi-tap prefiltered approximation on the equirectangular HDRI for smooth metallic roughness IBL
        let uv = dir_to_equirect_uv(dir);
        let spread = roughness * 0.06;
        var avg = textureSampleLevel(sky_hdri, sky_sampler, uv, 0.0).rgb;
        avg += textureSampleLevel(sky_hdri, sky_sampler, uv + vec2<f32>(spread, 0.0), 0.0).rgb;
        avg += textureSampleLevel(sky_hdri, sky_sampler, uv - vec2<f32>(spread, 0.0), 0.0).rgb;
        avg += textureSampleLevel(sky_hdri, sky_sampler, uv + vec2<f32>(0.0, spread), 0.0).rgb;
        avg += textureSampleLevel(sky_hdri, sky_sampler, uv - vec2<f32>(0.0, spread), 0.0).rgb;
        let hdri_ibl = (avg * 0.2) * frame.hdri_params.y;
        return mix(mix(crisp, diffuse_env, clamp(roughness * roughness * 0.82, 0.0, 0.90)), hdri_ibl, hdri_blend);
    }
    return mix(crisp, diffuse_env, clamp(roughness * roughness * 0.85, 0.0, 0.92));
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let world_far = frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let world_pos = world_far.xyz / max(abs(world_far.w), 1e-5) * sign(world_far.w);
    let ray_dir = normalize(world_pos - frame.camera_pos.xyz);

    if (frame.fog_params.w < 0.00001 && frame.hdri_params.x < 0.01) {
        let t = clamp(in.ndc.y * 0.5 + 0.5, 0.0, 1.0);
        let col = mix(frame.sky_params.rgb, frame.fog_params.rgb, t);
        return vec4<f32>(col, 1.0);
    }
    return vec4<f32>(evaluate_sky_radiance(ray_dir, true), 1.0);
}

// ============================================================================
// PASS 1B: Instanced & GPU-Skinned Cook-Torrance GGX PBR + CSM + 128 Lights
// ============================================================================

struct MeshVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

struct SkinnedVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(10) joints: vec4<u32>,
    @location(11) weights: vec4<f32>,
};

struct MeshVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) base_color: vec4<f32>,
    @location(5) material_flags: vec4<f32>,
};

@vertex
fn vs_mesh(in: MeshVertexIn, inst: InstanceIn) -> MeshVertexOut {
    var out: MeshVertexOut;
    let model = build_model_matrix(inst);
    var local_pos = in.position;
    let surface_mode = inst.material_flags.w;
    if (surface_mode > 2.5 && surface_mode < 3.5) {
        let t = frame.sky_params.w;
        local_pos.y += sin(local_pos.x * 16.0 + t * 2.1) * 0.014 + cos(local_pos.z * 14.0 - t * 1.7) * 0.014;
    }
    var world = model * vec4<f32>(local_pos, 1.0);
    if (surface_mode > 3.5 && surface_mode < 4.5) {
        let origin_xz = vec2<f32>(model[3][0], model[3][2]);
        world = apply_foliage_wind(world, in.position.y, origin_xz, frame.sky_params.w);
    }
    out.clip_position = frame.view_proj * world;
    out.world_pos = world.xyz;
    // The heightfield already supplies world-space gradients. For TRS instances
    // cancel scale twice to implement the inverse transpose for normals.
    let scale_sq = vec3<f32>(dot(model[0].xyz, model[0].xyz),
                             dot(model[1].xyz, model[1].xyz),
                             dot(model[2].xyz, model[2].xyz));
    let local_n = in.normal / max(scale_sq, vec3<f32>(1e-10));
    out.world_normal = select((model * vec4<f32>(local_n, 0.0)).xyz, in.normal, surface_mode > 4.5 && surface_mode < 6.5);
    out.uv = in.uv;
    out.color = in.color;
    out.base_color = inst.base_color;
    out.material_flags = inst.material_flags;
    return out;
}

@vertex
fn vs_skinned_mesh(in: SkinnedVertexIn, inst: InstanceIn) -> MeshVertexOut {
    var out: MeshVertexOut;
    let model = build_model_matrix(inst);
    let skin_m = compute_skin_matrix(in.joints, in.weights);
    let skinned_pos = skin_m * vec4<f32>(in.position, 1.0);
    let skinned_norm = (skin_m * vec4<f32>(in.normal, 0.0)).xyz;
    let world = model * skinned_pos;
    out.clip_position = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = (model * vec4<f32>(skinned_norm, 0.0)).xyz;
    out.uv = in.uv;
    out.color = in.color;
    out.base_color = inst.base_color;
    out.material_flags = inst.material_flags;
    return out;
}

fn perturb_normal(n: vec3<f32>, world_pos: vec3<f32>, uv: vec2<f32>, map_n: vec3<f32>) -> vec3<f32> {
    let dp1 = dpdx(world_pos);
    let dp2 = dpdy(world_pos);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);

    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t_vec = dp2perp * duv1.x + dp1perp * duv2.x;
    let b_vec = dp2perp * duv1.y + dp1perp * duv2.y;
    let invmax = inverseSqrt(max(dot(t_vec, t_vec), dot(b_vec, b_vec)) + 1e-6);
    let tbn_t = t_vec * invmax;
    let tbn_b = b_vec * invmax;
    return normalize(tbn_t * map_n.x + tbn_b * map_n.y + n * map_n.z);
}

fn distribution_ggx(n: vec3<f32>, h: vec3<f32>, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let ndoth = max(dot(n, h), 0.0);
    let ndoth2 = ndoth * ndoth;
    let denom = ndoth2 * (a2 - 1.0) + 1.0;
    return a2 / max(PI * denom * denom, 1e-5);
}

fn geometry_schlick_ggx(ndotv: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    return ndotv / max(ndotv * (1.0 - k) + k, 1e-5);
}

fn geometry_smith(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let ndotv = max(dot(n, v), 0.0);
    let ndotl = max(dot(n, l), 0.0);
    return geometry_schlick_ggx(ndotv, roughness) * geometry_schlick_ggx(ndotl, roughness);
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn fresnel_schlick_roughness(cos_theta: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn evaluate_pbr_light(
    albedo: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    radiance: vec3<f32>,
    metallic: f32,
    roughness: f32,
    f0: vec3<f32>,
) -> vec3<f32> {
    let ndotl = max(dot(n, l), 0.0);
    if (ndotl <= 0.0001) {
        return vec3<f32>(0.0);
    }
    let h = normalize(v + l);
    let ndf = distribution_ggx(n, h, roughness);
    let g = geometry_smith(n, v, l, roughness);
    let f = fresnel_schlick(max(dot(h, v), 0.0), f0);

    let ndotv = max(dot(n, v), 0.001);
    let spec = (ndf * g * f) / max(4.0 * ndotv * ndotl, 0.001);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    return (kd * albedo / PI + spec) * radiance * ndotl;
}

fn sample_cascade_pcf(
    world_pos: vec3<f32>,
    normal: vec3<f32>,
    layer: i32,
    lvp: mat4x4<f32>,
    bias: f32,
    angle: f32,
    bias_scale: f32,
) -> vec2<f32> {
    let biased_pos = world_pos + normal * (0.032 + f32(layer) * 0.028) * bias_scale;
    let light_clip = lvp * vec4<f32>(biased_pos, 1.0);
    let proj = light_clip.xyz / max(light_clip.w, 1e-5);
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);

    let inside = uv.x >= 0.015 && uv.x <= 0.985 && uv.y >= 0.015 && uv.y <= 0.985 && proj.z >= 0.0 && proj.z <= 1.0;
    let texel = (1.65 + f32(layer) * 0.45) / 2048.0;
    let depth = proj.z - bias;
    let cs = cos(angle);
    let sn = sin(angle);

    let poisson = array<vec2<f32>, 12>(
        vec2<f32>(-0.326, -0.406),
        vec2<f32>(-0.840, -0.074),
        vec2<f32>(-0.696,  0.457),
        vec2<f32>(-0.203,  0.621),
        vec2<f32>( 0.962, -0.195),
        vec2<f32>( 0.473, -0.480),
        vec2<f32>( 0.519,  0.767),
        vec2<f32>( 0.185, -0.893),
        vec2<f32>( 0.507,  0.064),
        vec2<f32>( 0.896,  0.412),
        vec2<f32>(-0.322, -0.933),
        vec2<f32>(-0.792, -0.598),
    );

    var vis = 0.0;
    for (var i = 0; i < 12; i++) {
        let p = poisson[i];
        let rot = vec2<f32>(p.x * cs - p.y * sn, p.x * sn + p.y * cs) * texel;
        vis += textureSampleCompare(shadow_map, shadow_sampler, clamp(uv + rot, vec2<f32>(0.0), vec2<f32>(1.0)), layer, depth);
    }
    return vec2<f32>(vis / 12.0, select(0.0, 1.0, inside));
}

fn sample_csm_shadow(world_pos: vec3<f32>, normal: vec3<f32>, pixel: vec2<f32>) -> vec2<f32> {
    if (frame.render_flags.w < 0.5) {
        return vec2<f32>(1.0, 0.0);
    }
    let angle = ign_noise(pixel) * 6.2831853;
    // Cinematic softness widens the Poisson kernel up to 4x; 0 multiplies by exactly 1.
    let soft = 1.0 + clamp(frame.cine_params.x, 0.0, 1.0) * 3.0;
    // Rig bias multiplier; 1 exactly without a rig.
    let bm = 1.0 + frame.cine_params.z;
    let c0 = sample_cascade_pcf(world_pos, normal, 0, frame.light_view_proj_0, 0.00055 * soft * bm, angle, bm);
    let c1 = sample_cascade_pcf(world_pos, normal, 1, frame.light_view_proj_1, 0.00095 * soft * bm, angle, bm);
    let c2 = sample_cascade_pcf(world_pos, normal, 2, frame.light_view_proj_2, 0.0016 * soft * bm, angle, bm);

    if (c0.y > 0.5) {
        return vec2<f32>(c0.x, 0.0);
    }
    if (c1.y > 0.5) {
        return vec2<f32>(c1.x, 1.0);
    }
    if (c2.y > 0.5) {
        return vec2<f32>(c2.x, 2.0);
    }
    return vec2<f32>(1.0, 2.0);
}

// Cinema 44 material profiles. 0 none, 1 skin, 2 hair, 3 cloth, 4 metal, 5 glass.
fn cine_profile(mode: f32) -> i32 {
    if (mode > 6.5 && mode < 11.5) {
        return i32(mode + 0.5) - 6;
    }
    return 0;
}

// Kajiya-Kay strand highlight around tangent t.
fn strand_spec(t: vec3<f32>, h: vec3<f32>, e: f32) -> f32 {
    let th = dot(t, h);
    return pow(sqrt(max(1.0 - th * th, 0.0)), e);
}

// One light on a surface. Without a profile (or for metal) this is exactly evaluate_pbr_light.
fn eval_light(profile: i32, strength: f32, albedo: vec3<f32>, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, radiance: vec3<f32>, metallic: f32, roughness: f32, f0: vec3<f32>) -> vec3<f32> {
    if (profile == 0 || profile == 4) {
        return evaluate_pbr_light(albedo, n, v, l, radiance, metallic, roughness, f0);
    }
    if (profile == 5) {
        // Glass reflects only; its color comes from the transmission draw.
        return evaluate_pbr_light(vec3<f32>(0.0), n, v, l, radiance, 0.0, roughness, vec3<f32>(0.04));
    }
    let ndl = dot(n, l);
    let ndv = max(dot(n, v), 0.001);
    let h = normalize(v + l);
    if (profile == 1) {
        // Skin: wrapped diffuse, a warm band at the terminator, broad and weak highlights.
        let w = 0.5 * strength;
        let wrap = max((ndl + w) / (1.0 + w), 0.0);
        let band = clamp(wrap - max(ndl, 0.0), 0.0, 1.0) * strength;
        let diffuse = albedo / PI * (vec3<f32>(wrap) + band * vec3<f32>(0.9, 0.3, 0.18));
        var spec = vec3<f32>(0.0);
        if (ndl > 0.0001) {
            let r = max(roughness, 0.45);
            let f = fresnel_schlick(max(dot(h, v), 0.0), vec3<f32>(0.028));
            spec = distribution_ggx(n, h, r) * geometry_smith(n, v, l, r) * f / max(4.0 * ndv * ndl, 0.001) * ndl * 0.5;
        }
        return (diffuse + spec) * radiance;
    }
    if (profile == 2) {
        // Hair: strands assumed to run down the surface (world up projected on it).
        let up = vec3<f32>(0.0, 1.0, 0.0);
        var t = up - n * dot(n, up);
        if (dot(t, t) < 1e-4) {
            t = vec3<f32>(1.0, 0.0, 0.0) - n * n.x;
        }
        t = normalize(t);
        let e1 = mix(300.0, 24.0, roughness);
        let lit = max(ndl, 0.0);
        let s1 = strand_spec(normalize(t + n * 0.1), h, e1);
        let s2 = strand_spec(normalize(t - n * 0.15), h, e1 * 0.25);
        let spec = (vec3<f32>(s1) * 0.35 + albedo * s2 * 1.2) * strength * lit;
        let diffuse = albedo / PI * max((ndl + 0.25) / 1.25, 0.0);
        return (diffuse + spec) * radiance;
    }
    // Cloth: soft wrapped diffuse plus a grazing fiber sheen (Charlie distribution).
    let diffuse = albedo / PI * max((ndl + 0.2) / 1.2, 0.0);
    var sheen = vec3<f32>(0.0);
    if (ndl > 0.0001) {
        let ndh = max(dot(n, h), 0.0);
        let inv_r = 1.0 / max(roughness, 0.1);
        let d = (2.0 + inv_r) * pow(max(1.0 - ndh * ndh, 0.0), 0.5 * inv_r) / (2.0 * PI);
        let vis = 1.0 / max(4.0 * (ndl + ndv - ndl * ndv), 0.001);
        sheen = sqrt(max(albedo, vec3<f32>(0.0))) * d * vis * strength * ndl;
    }
    return (diffuse + sheen) * radiance;
}

// Cinema 44 glass, first draw: multiplies what is behind by the per-channel transmission
// (surface color x tint) x (1 - opacity) x (1 - Fresnel). The albedo texture is ignored here.
@fragment
fn fs_glass_transmit(in: MeshVertexOut) -> @location(0) vec4<f32> {
    let tint = clamp(in.base_color.rgb * in.color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let f = 0.04 + 0.96 * pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 5.0);
    let opacity = clamp(in.material_flags.x, 0.0, 1.0);
    return vec4<f32>(tint * (1.0 - opacity) * (1.0 - f), 1.0);
}

@fragment
fn fs_mesh(in: MeshVertexOut) -> @location(0) vec4<f32> {
    let tex_sample = textureSample(base_tex, base_sampler, in.uv);
    let map_sample = textureSample(normal_tex, base_sampler, in.uv).xyz * 2.0 - vec3<f32>(1.0);
    let albedo = tex_sample * in.base_color * in.color;
    // Cinema 42: the reflection pass clips geometry on or behind the mirror plane.
    let mirror_plane = frame.mirror_plane;
    if (dot(mirror_plane.xyz, mirror_plane.xyz) > 0.25 && dot(mirror_plane.xyz, in.world_pos) + mirror_plane.w < 0.002) {
        discard;
    }
    let is_mirror = in.material_flags.w > 5.5 && in.material_flags.w < 6.5;
    if (albedo.a < 0.02 && !is_mirror) {
        discard;
    }

    let selected = in.material_flags.z;
    let surface_mode = in.material_flags.w;
    let debug_mode = i32(frame.render_flags.y + 0.5);

    let geom_n = normalize(in.world_normal);
    var n = perturb_normal(geom_n, in.world_pos, in.uv, mix(vec3<f32>(0.0, 0.0, 1.0), map_sample, 0.62));
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    // Cinema 44 glass is two-sided: its back faces are shaded with the normal toward the eye
    // (otherwise grazing Fresnel would mirror the whole sky on them).
    if (cine_profile(in.material_flags.w) == 5 && dot(n, v) < 0.0) {
        n = -n;
    }
    let l = normalize(-frame.light_dir.xyz);

    if (debug_mode == 1) {
        return vec4<f32>(albedo.rgb, albedo.a);
    }
    if (debug_mode == 2) {
        return vec4<f32>(n * 0.5 + vec3<f32>(0.5), 1.0);
    }
    if (debug_mode == 5) {
        let shade = 0.55 + 0.45 * clamp(geom_n.y * 0.5 + 0.5, 0.0, 1.0);
        return vec4<f32>(vec3<f32>(0.08, 0.11, 0.16) * shade, 1.0);
    }

    var final_rgb: vec3<f32>;
    var out_alpha = albedo.a;

    if (surface_mode > 0.5 && surface_mode < 1.5) {
        final_rgb = albedo.rgb;
    } else if (surface_mode > 2.5 && surface_mode < 3.5) {
        // Upgraded AAA Stylized/Realistic Water: multi-directional waves + animated caustics + Fresnel sky reflection + fog
        let t = frame.sky_params.w;
        let wp = in.world_pos.xz;
        let ripple = noise2d(wp * 1.35 + vec2<f32>(t * 0.45, -t * 0.32)) - 0.5;
        let wx = cos(wp.x * 1.9 + t * 2.1) * 0.062
            + sin(wp.y * 2.7 - t * 1.65) * 0.044
            + cos((wp.x + wp.y) * 3.4 + t * 2.6) * 0.025
            + ripple * 0.04;
        let wz = sin(wp.y * 2.1 + t * 1.8) * 0.062
            + cos(wp.x * 3.1 + t * 1.35) * 0.036
            + sin((wp.x - wp.y) * 3.2 - t * 2.3) * 0.025
            - ripple * 0.04;
        let wn = normalize(vec3<f32>(wx, 1.0, wz));
        let ndotv_w = clamp(dot(wn, v), 0.0, 1.0);
        let fresnel = 0.04 + 0.96 * pow(1.0 - ndotv_w, 4.2);
        let refl_col = evaluate_sky_radiance(reflect(-v, wn), true);
        let h = normalize(l + v);
        let glint = pow(max(dot(wn, h), 0.0), 210.0) * 3.8 + pow(max(dot(wn, h), 0.0), 36.0) * 0.32;

        // Animated underwater caustics shimmering in shallow turquoise water
        let c1 = noise2d(wp * 2.2 + vec2<f32>(t * 0.65, t * 0.42));
        let c2 = noise2d(wp * 2.8 - vec2<f32>(t * 0.52, -t * 0.61));
        let caustics = pow(clamp(1.0 - abs(c1 - c2) * 2.4, 0.0, 1.0), 4.0) * 0.32;

        let deep = vec3<f32>(0.018, 0.13, 0.25);
        let shallow = vec3<f32>(0.05, 0.44, 0.56);
        let water_body = mix(deep, shallow, clamp(0.32 + (1.0 - fresnel) * 0.42, 0.0, 1.0))
            + frame.light_color.rgb * caustics * (1.0 - fresnel * 0.7);

        let foam_noise = noise2d(wp * 1.85 + vec2<f32>(t * 0.35, -t * 0.28));
        let crest = smoothstep(0.66, 0.92, foam_noise * 0.72 + (sin(wp.x * 2.4 + t) * cos(wp.y * 2.4 - t * 0.8) * 0.5 + 0.5) * 0.28);
        let foam = crest * 0.20;

        final_rgb = mix(water_body, refl_col * 1.08, clamp(fresnel * 0.90, 0.08, 0.94))
            + frame.light_color.rgb * glint
            + vec3<f32>(foam);

        // Seamless horizon fog blend on distant water
        let fog_density = frame.fog_params.w;
        if (fog_density > 0.0001 && frame.hdri_params.x < 0.5) {
            let dist = length(frame.camera_pos.xyz - in.world_pos);
            let fog_factor = 1.0 - exp(-pow(dist * fog_density * 0.85, 1.5));
            final_rgb = mix(final_rgb, frame.fog_params.rgb, clamp(fog_factor, 0.0, 0.88));
        }
        out_alpha = mix(0.84, 0.96, fresnel);
    } else {
        let csm = sample_csm_shadow(in.world_pos, geom_n, in.clip_position.xy);
        // Rig shadow strength; a fade of 0 returns csm.x exactly.
        let shadow = mix(1.0, csm.x, 1.0 - frame.cine_params.y);
        let cascade_id = csm.y;
        if (debug_mode == 3) {
            return vec4<f32>(vec3<f32>(shadow), 1.0);
        }
        if (debug_mode == 4) {
            var tint = vec3<f32>(0.22, 0.92, 0.45);
            if (cascade_id > 1.5) {
                tint = vec3<f32>(0.28, 0.55, 0.98);
            } else if (cascade_id > 0.5) {
                tint = vec3<f32>(0.98, 0.82, 0.24);
            }
            return vec4<f32>(tint * (0.45 + 0.55 * shadow), 1.0);
        }

        // Cinema 44 profiles (modes 7 to 11): x holds the profile strength or glass opacity.
        let profile = cine_profile(surface_mode);
        let pstrength = clamp(in.material_flags.x, 0.0, 1.0);
        var metallic = clamp(in.material_flags.x, 0.0, 1.0);
        if (profile > 0 && profile != 4) {
            metallic = 0.0;
        }
        var surf_albedo = albedo.rgb;
        var roughness = clamp(in.material_flags.y, 0.05, 1.0);
        if (surface_mode > 4.5 && surface_mode < 5.5) {
            // World-space procedural terrain splatting (macro grass variation + rock strata + alpine snow)
            let macro_n = noise2d(in.world_pos.xz * 0.16);
            let detail_n = noise2d(in.world_pos.xz * 0.78);
            let meadow = surf_albedo * mix(0.84, 1.15, macro_n * 0.65 + detail_n * 0.35);
            let slope = smoothstep(0.14, 0.42, 1.0 - clamp(geom_n.y, 0.0, 1.0));
            let strata = 0.76 + 0.24 * sin(in.world_pos.y * 6.2 + detail_n * 3.8);
            let cliff_rock = vec3<f32>(0.36, 0.35, 0.34) * strata * (0.85 + 0.30 * macro_n);
            let snow = smoothstep(2.45, 3.35, in.world_pos.y + macro_n * 0.45) * (1.0 - slope * 0.65);
            let snow_col = vec3<f32>(0.91, 0.94, 0.99);
            surf_albedo = mix(meadow, cliff_rock, slope);
            surf_albedo = mix(surf_albedo, snow_col, snow);
            roughness = mix(mix(roughness, 0.90, slope), 0.38, snow);
        }
        let f0 = mix(vec3<f32>(0.04), surf_albedo, metallic);
        let ndotv = max(dot(n, v), 0.001);

        // 1. Directional Sun (Cook-Torrance GGX + CSM Soft Shadows)
        let sun_radiance = frame.light_color.rgb * frame.light_color.w * 1.45;
        let sun_direct = eval_light(profile, pstrength, surf_albedo, n, v, l, sun_radiance, metallic, roughness, f0) * shadow;

        // 2. Up to 128 Dynamic Point Lights via GPU Storage Buffer (fast distance culling!)
        var point_contrib = vec3<f32>(0.0);
        let pl_count = min(u32(frame.render_flags.x + 0.5), 128u);
        for (var i = 0u; i < pl_count; i++) {
            let pl = point_lights[i];
            let to_light = pl.pos_radius.xyz - in.world_pos;
            let radius = max(pl.pos_radius.w, 0.1);
            let dist_sq = dot(to_light, to_light);
            if (dist_sq < radius * radius) {
                let dist = sqrt(dist_sq);
                let norm_d = clamp(1.0 - dist_sq / (radius * radius), 0.0, 1.0);
                let atten = (norm_d * norm_d) / (1.0 + dist_sq * 0.18);
                let pl_dir = to_light / max(dist, 1e-4);
                var spot_atten = 1.0;
                if (pl.spot_params.y > 0.5) {
                    let light_to_frag = -pl_dir;
                    let cos_theta = dot(light_to_frag, normalize(pl.dir_inner.xyz));
                    spot_atten = smoothstep(pl.spot_params.x, pl.dir_inner.w, cos_theta);
                }
                let pl_rad = pl.color_intensity.rgb * pl.color_intensity.w * 2.2 * atten * spot_atten;
                point_contrib += eval_light(profile, pstrength, surf_albedo, n, v, pl_dir, pl_rad, metallic, roughness, f0);
            }
        }

        // Cinema 41: photographic fill and rim (directional, no shadows).
        var rig_contrib = vec3<f32>(0.0);
        if (frame.rig_fill.w > 0.5) {
            rig_contrib += eval_light(profile, pstrength, surf_albedo, n, v, normalize(frame.rig_fill.xyz), frame.rig_fill_color.rgb, metallic, roughness, f0);
        }
        if (frame.rig_rim.w > 0.5) {
            let lr = normalize(frame.rig_rim.xyz);
            let edge = pow(1.0 - ndotv, 3.0) * clamp(dot(n, lr) + 0.35, 0.0, 1.0);
            rig_contrib += eval_light(profile, pstrength, surf_albedo, n, v, lr, frame.rig_rim_color.rgb, metallic, roughness, f0)
                + surf_albedo * frame.rig_rim_color.rgb * edge * 0.5;
        }

        // 3. Hemisphere Sky GI + HDRI / Procedural Split-Sum Specular IBL
        let f_ibl = fresnel_schlick_roughness(ndotv, f0, roughness);
        let kd_ibl = (vec3<f32>(1.0) - f_ibl) * (1.0 - metallic);
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let sky_gi = mix(vec3<f32>(0.22, 0.30, 0.44), frame.sky_params.rgb * 0.85 + frame.fog_params.rgb * 0.30, 0.72);
        let ground_gi = frame.ambient_color.rgb * 0.70 + vec3<f32>(0.055, 0.062, 0.075);
        let proc_irrad = mix(ground_gi, sky_gi, hemi);
        let hdri_irrad = sample_sky_ibl(n, 0.88);
        var irradiance = mix(proc_irrad, hdri_irrad, clamp(frame.hdri_params.x * 0.85, 0.0, 0.85));
        if (frame.rig_ambient.w > 0.5) {
            irradiance = frame.rig_ambient.rgb * mix(0.55, 1.0, hemi) * 2.0;
        }
        let diffuse_ibl = kd_ibl * surf_albedo * irradiance * 1.15;

        let refl_dir = reflect(-v, n);
        let prefiltered = sample_sky_ibl(refl_dir, roughness);
        var spec_ibl = prefiltered * f_ibl * (1.0 - roughness * 0.65) * 0.78;
        if (frame.rig_ambient.w > 0.5) {
            spec_ibl *= clamp(frame.rig_ambient.w - 1.0, 0.0, 1.0);
        }

        // Skin keeps restrained reflections; cloth has no sharp ones.
        if (profile == 1) {
            spec_ibl *= 0.45;
        }
        if (profile == 3) {
            spec_ibl *= 0.25;
        }
        let height_ao = clamp(0.76 + 0.24 * clamp(in.world_pos.y * 0.55, 0.0, 1.0), 0.76, 1.0);
        let rim = pow(1.0 - ndotv, 3.6) * 0.11 * frame.fog_params.rgb * (1.0 - roughness * 0.5);

        final_rgb = (diffuse_ibl + spec_ibl) * height_ao + sun_direct + point_contrib + rim + rig_contrib;
        // Glass surface term, added over the transmission draw (fs_glass_transmit).
        if (profile == 5) {
            let fg = fresnel_schlick(ndotv, vec3<f32>(0.04));
            final_rgb = prefiltered * fg + sun_direct + point_contrib + rig_contrib + surf_albedo * irradiance * pstrength * 0.25;
            out_alpha = 1.0;
        }

        if (surface_mode > 1.5 && surface_mode < 2.5) {
            let pulse = 0.88 + 0.15 * sin(frame.sky_params.w * 3.2);
            final_rgb += albedo.rgb * 1.55 * pulse;
        }

        let fog_density = frame.fog_params.w;
        if (fog_density > 0.0001 && frame.hdri_params.x < 0.5 && profile != 5) {
            let dist = length(frame.camera_pos.xyz - in.world_pos);
            let height_damp = exp(-max(in.world_pos.y, 0.0) * 0.045);
            let fog_factor = 1.0 - exp(-pow(dist * fog_density * (0.65 + 0.35 * height_damp), 1.55));
            let sun_scatter = pow(max(dot(-v, l), 0.0), 6.0) * 0.32;
            let fog_col = frame.fog_params.rgb + frame.light_color.rgb * sun_scatter;
            final_rgb = mix(final_rgb, fog_col, clamp(fog_factor, 0.0, 0.88));
        }
    }

    // Cinema 42 mirror surface: the reflection pass rendered from the reflected camera,
    // sampled at this pixel. Seen from behind (or without a reflection) it is a dark back.
    if (is_mirror) {
        let dims = vec2<f32>(textureDimensions(base_tex));
        let suv = in.clip_position.xy / max(dims, vec2<f32>(1.0));
        let facing = dot(geom_n, frame.camera_pos.xyz - in.world_pos) > 0.0;
        var mirror_rgb = vec3<f32>(0.025, 0.025, 0.03);
        if (in.material_flags.x > 0.5 && facing) {
            mirror_rgb = textureSampleLevel(base_tex, base_sampler, suv, 0.0).rgb * in.base_color.rgb;
        }
        return vec4<f32>(mirror_rgb, 1.0);
    }

    if (selected > 0.5) {
        let rim = pow(1.0 - clamp(abs(dot(geom_n, v)), 0.0, 1.0), 2.1);
        let pulse = 0.86 + 0.14 * sin(frame.sky_params.w * 5.0);
        final_rgb = mix(final_rgb, vec3<f32>(1.35, 0.72, 0.14), (0.10 + 0.68 * rim) * pulse);
    }

    return vec4<f32>(final_rgb, out_alpha);
}

// ============================================================================
// PASS 1C: Additive 3D Particles VFX
// ============================================================================

struct ParticleVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct ParticleOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_particle(in: ParticleVertexIn) -> ParticleOut {
    var out: ParticleOut;
    out.clip_position = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_particle(in: ParticleOut) -> @location(0) vec4<f32> {
    let d = length(in.uv - vec2<f32>(0.5));
    let glow = 1.0 - smoothstep(0.0, 0.5, d);
    let core = glow * glow;
    return vec4<f32>(in.color.rgb * core * 2.2, in.color.a * core);
}

// ============================================================================
// PASS 1D: Debug Grid, Interactive Gizmos, Sims Placement Ring & Colliders
// ============================================================================

struct LineVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(in: LineVertexIn) -> LineVertexOut {
    var out: LineVertexOut;
    out.clip_position = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_line(in: LineVertexOut) -> @location(0) vec4<f32> {
    return in.color;
}

// ============================================================================
// PASS 1E: Hardware MSAA 4x Depth Resolve -> 1x Depth Buffer for SSAO
// ============================================================================

@group(0) @binding(0)
var msaa_depth_tex: texture_depth_multisampled_2d;

@fragment
fn fs_depth_resolve(in: PostOut) -> @builtin(frag_depth) f32 {
    let dims = vec2<i32>(textureDimensions(msaa_depth_tex));
    let px = clamp(vec2<i32>(in.uv * vec2<f32>(dims)), vec2<i32>(0, 0), max(dims - vec2<i32>(1, 1), vec2<i32>(0, 0)));
    return textureLoad(msaa_depth_tex, px, 0);
}

// ============================================================================
// PASS 2 & 3: HDR Post-Processing (Bloom + Rotated SSAO + FXAA + ACES Filmic)
// ============================================================================

struct PostParams {
    // x = exposure, y = bloom_intensity, z = ssao_strength, w = saturation
    tone: vec4<f32>,
    // x = vignette_strength, y = contrast, z = chromatic_aberration, w = unused
    fx: vec4<f32>,
    // x = dof_strength, y = dof_focus_distance, z = dof_focus_range, w = stable film kernel
    dof: vec4<f32>,
    // x = LUT blend (0 skips grading), y = LUT size
    grade: vec4<f32>,
    // rgb = fog color, w = extinction per metre (0 skips fog)
    fog: vec4<f32>,
    // xy = sun uv, z = shaft strength (0 skips), w = camera facing the sun
    shafts: vec4<f32>,
    // x = camera near, y = camera far
    planes: vec4<f32>,
    // Stage atmosphere fog: rgb color, w density per metre (0 skips)
    stage_fog: vec4<f32>,
    // x = start distance, y = base height, z = height falloff, w = max opacity
    stage_fog_shape: vec4<f32>,
    // xyz = camera position
    eye: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
};

@group(0) @binding(0)
var post_tex_a: texture_2d<f32>;

@group(0) @binding(1)
var post_tex_b: texture_2d<f32>;

@group(0) @binding(2)
var post_sampler: sampler;

@group(0) @binding(3)
var post_depth: texture_depth_2d;

@group(0) @binding(4)
var<uniform> post_params: PostParams;

@group(0) @binding(5)
var post_lut: texture_3d<f32>;

struct PostOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) idx: u32) -> PostOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var out: PostOut;
    let p = pos[idx];
    out.clip_position = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_bloom_extract(in: PostOut) -> @location(0) vec4<f32> {
    let hdr = textureSample(post_tex_a, post_sampler, in.uv).rgb;
    let luma = dot(hdr, vec3<f32>(0.2126, 0.7152, 0.0722));
    let knee = 0.25;
    let soft = clamp(luma - 1.05 + knee, 0.0, 2.0 * knee);
    let contrib = max(luma - 1.05, (soft * soft) / (4.0 * knee + 1e-5)) / max(luma, 0.001);
    return vec4<f32>(hdr * contrib, 1.0);
}

@fragment
fn fs_bloom_blur_h(in: PostOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(post_tex_a));
    let step = vec2<f32>(1.8 / max(dims.x, 1.0), 0.0);
    var sum = textureSample(post_tex_a, post_sampler, in.uv).rgb * 0.227;
    sum += textureSample(post_tex_a, post_sampler, in.uv + step * 1.0).rgb * 0.194;
    sum += textureSample(post_tex_a, post_sampler, in.uv - step * 1.0).rgb * 0.194;
    sum += textureSample(post_tex_a, post_sampler, in.uv + step * 2.0).rgb * 0.121;
    sum += textureSample(post_tex_a, post_sampler, in.uv - step * 2.0).rgb * 0.121;
    sum += textureSample(post_tex_a, post_sampler, in.uv + step * 3.0).rgb * 0.054;
    sum += textureSample(post_tex_a, post_sampler, in.uv - step * 3.0).rgb * 0.054;
    return vec4<f32>(sum, 1.0);
}

@fragment
fn fs_bloom_blur_v(in: PostOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(post_tex_a));
    let step = vec2<f32>(0.0, 1.8 / max(dims.y, 1.0));
    var sum = textureSample(post_tex_a, post_sampler, in.uv).rgb * 0.227;
    sum += textureSample(post_tex_a, post_sampler, in.uv + step * 1.0).rgb * 0.194;
    sum += textureSample(post_tex_a, post_sampler, in.uv - step * 1.0).rgb * 0.194;
    sum += textureSample(post_tex_a, post_sampler, in.uv + step * 2.0).rgb * 0.121;
    sum += textureSample(post_tex_a, post_sampler, in.uv - step * 2.0).rgb * 0.121;
    sum += textureSample(post_tex_a, post_sampler, in.uv + step * 3.0).rgb * 0.054;
    sum += textureSample(post_tex_a, post_sampler, in.uv - step * 3.0).rgb * 0.054;
    return vec4<f32>(sum, 1.0);
}

fn linearize_depth(d: f32) -> f32 {
    let near = 0.1;
    let far = 500.0;
    return (near * far) / max(far - d * (far - near), 0.001);
}

fn compute_ssao(uv: vec2<f32>, pixel: vec2<f32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(post_depth));
    let max_coord = max(dims - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let center_px = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0, 0), max_coord);
    let raw_d = textureLoad(post_depth, center_px, 0);
    if (raw_d >= 0.999) {
        return 1.0;
    }
    let center_z = linearize_depth(raw_d);
    let rot_ang = ign_noise(pixel) * 6.2831853;
    let radius_px = clamp(18.0 / max(center_z * 0.35, 1.0), 3.0, 14.0);

    var occ = 0.0;
    for (var i = 0; i < 12; i++) {
        let fi = f32(i) + 0.5;
        let r = sqrt(fi / 12.0) * radius_px;
        let theta = fi * 2.3999632 + rot_ang;
        let off = vec2<i32>(i32(round(cos(theta) * r)), i32(round(sin(theta) * r)));
        let sc = clamp(center_px + off, vec2<i32>(0, 0), max_coord);
        let sample_z = linearize_depth(textureLoad(post_depth, sc, 0));
        let diff = center_z - sample_z;
        if (diff > 0.05 && diff < 1.45) {
            occ += 1.0 - smoothstep(0.05, 1.45, diff);
        }
    }
    return clamp(1.0 - (occ / 12.0) * 0.46, 0.54, 1.0);
}

fn rgb_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn sample_fxaa_hdr(uv: vec2<f32>) -> vec3<f32> {
    let dims = vec2<f32>(textureDimensions(post_tex_a));
    let inv_res = vec2<f32>(1.0) / max(dims, vec2<f32>(1.0));

    let rgb_m = textureSample(post_tex_a, post_sampler, uv).rgb;
    let rgb_nw = textureSample(post_tex_a, post_sampler, uv + vec2<f32>(-1.0, -1.0) * inv_res).rgb;
    let rgb_ne = textureSample(post_tex_a, post_sampler, uv + vec2<f32>( 1.0, -1.0) * inv_res).rgb;
    let rgb_sw = textureSample(post_tex_a, post_sampler, uv + vec2<f32>(-1.0,  1.0) * inv_res).rgb;
    let rgb_se = textureSample(post_tex_a, post_sampler, uv + vec2<f32>( 1.0,  1.0) * inv_res).rgb;

    let luma_m = rgb_luma(rgb_m);
    let luma_nw = rgb_luma(rgb_nw);
    let luma_ne = rgb_luma(rgb_ne);
    let luma_sw = rgb_luma(rgb_sw);
    let luma_se = rgb_luma(rgb_se);

    let luma_min = min(luma_m, min(min(luma_nw, luma_ne), min(luma_sw, luma_se)));
    let luma_max = max(luma_m, max(max(luma_nw, luma_ne), max(luma_sw, luma_se)));
    let luma_range = luma_max - luma_min;
    if (luma_range < max(0.0312, luma_max * 0.08)) {
        return rgb_m;
    }

    var dir = vec2<f32>(
        -((luma_nw + luma_ne) - (luma_sw + luma_se)),
        ((luma_nw + luma_sw) - (luma_ne + luma_se)),
    );
    let dir_reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * 0.03125, 1.0 / 128.0);
    let rcp_dir_min = 1.0 / (min(abs(dir.x), abs(dir.y)) + dir_reduce);
    dir = clamp(dir * rcp_dir_min, vec2<f32>(-8.0), vec2<f32>(8.0)) * inv_res;

    let rgb_a = 0.5 * (
        textureSample(post_tex_a, post_sampler, uv + dir * (1.0 / 3.0 - 0.5)).rgb
        + textureSample(post_tex_a, post_sampler, uv + dir * (2.0 / 3.0 - 0.5)).rgb
    );
    let rgb_b = rgb_a * 0.5 + 0.25 * (
        textureSample(post_tex_a, post_sampler, uv + dir * -0.5).rgb
        + textureSample(post_tex_a, post_sampler, uv + dir * 0.5).rgb
    );
    let luma_b = rgb_luma(rgb_b);
    if (luma_b < luma_min || luma_b > luma_max) {
        return rgb_a;
    }
    return rgb_b;
}

fn apply_cinematic_dof(uv: vec2<f32>, pixel: vec2<f32>, center_rgb: vec3<f32>) -> vec3<f32> {
    let strength = clamp(post_params.dof.x, 0.0, 1.5);
    if (strength < 0.005) {
        return center_rgb;
    }
    let dims_i = vec2<i32>(textureDimensions(post_depth));
    let max_c = max(dims_i - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let center_px = clamp(vec2<i32>(uv * vec2<f32>(dims_i)), vec2<i32>(0, 0), max_c);
    let center_z = linearize_depth(textureLoad(post_depth, center_px, 0));
    let focus_dist = max(post_params.dof.y, 1.0);
    let focus_range = max(post_params.dof.z, 1.0);
    let coc = clamp((abs(center_z - focus_dist) - focus_range * 0.35) / focus_range, 0.0, 1.0) * strength;
    if (coc < 0.015) {
        return center_rgb;
    }

    let inv_res = vec2<f32>(1.0) / max(vec2<f32>(dims_i), vec2<f32>(1.0));
    let radius = coc * 6.5;
    // Film only: fixed disk weights avoid spatial noise from per-pixel rotation.
    if (post_params.dof.w > 0.5) {
        var color_sum = center_rgb;
        var weight_sum = 1.0;
        for (var y = -3; y <= 3; y++) {
            for (var x = -3; x <= 3; x++) {
                let d2 = x*x + y*y;
                if (d2 == 0 || d2 > 10) { continue; }
                let offset = vec2<f32>(f32(x), f32(y)) * (radius * 0.215) * inv_res;
                let tap = clamp(uv + offset, vec2<f32>(0.0), vec2<f32>(1.0));
                let at = clamp(vec2<i32>(tap * vec2<f32>(dims_i)), vec2<i32>(0), max_c);
                let z = linearize_depth(textureLoad(post_depth, at, 0));
                let visibility = smoothstep(-0.8, -0.1, z - center_z);
                let weight = exp(-0.18 * f32(d2)) * visibility;
                color_sum += textureSampleLevel(post_tex_a, post_sampler, tap, 0.0).rgb * weight;
                weight_sum += weight;
            }
        }
        return color_sum / weight_sum;
    }
    let rot = ign_noise(pixel) * 6.2831853;
    var acc = center_rgb;
    var total_w = 1.0;
    for (var i = 0; i < 8; i++) {
        let fi = f32(i) + 0.5;
        let r = sqrt(fi / 8.0) * radius;
        let theta = fi * 2.3999632 + rot;
        let suv = clamp(uv + vec2<f32>(cos(theta), sin(theta)) * r * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
        let spx = clamp(vec2<i32>(suv * vec2<f32>(dims_i)), vec2<i32>(0, 0), max_c);
        let sz = linearize_depth(textureLoad(post_depth, spx, 0));
        // Prevent crisp in-focus foreground objects from bleeding into blurred backgrounds
        let w = select(0.35, 1.0, sz >= center_z - 1.2);
        acc += textureSampleLevel(post_tex_a, post_sampler, suv, 0.0).rgb * w;
        total_w += w;
    }
    return acc / total_w;
}

fn camera_depth(raw: f32) -> f32 {
    let near = max(post_params.planes.x, 0.001);
    let far = max(post_params.planes.y, near + 0.001);
    return (near * far) / max(far - raw * (far - near), 0.001);
}

// Depth fog plus radial light shafts toward the sun through unoccluded (sky) depth.
fn apply_cinematic_fog(uv: vec2<f32>, color: vec3<f32>) -> vec3<f32> {
    let dims_i = vec2<i32>(textureDimensions(post_depth));
    let max_c = max(dims_i - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let px = clamp(vec2<i32>(uv * vec2<f32>(dims_i)), vec2<i32>(0, 0), max_c);
    let raw = textureLoad(post_depth, px, 0);
    let dist = select(camera_depth(raw), max(post_params.planes.y, 1.0), raw >= 0.9999);
    let transmit = exp(-max(post_params.fog.w, 0.0) * dist);
    var out = mix(post_params.fog.rgb, color, transmit);
    let strength = clamp(post_params.shafts.z, 0.0, 2.0);
    if (strength > 0.0 && post_params.shafts.w > 0.0) {
        let sun = post_params.shafts.xy;
        let delta = (uv - sun) / 32.0;
        var p = uv;
        var decay = 1.0;
        var acc = 0.0;
        for (var i = 0; i < 32; i++) {
            p -= delta;
            let q = clamp(vec2<i32>(clamp(p, vec2<f32>(0.0), vec2<f32>(1.0)) * vec2<f32>(dims_i)), vec2<i32>(0, 0), max_c);
            acc += select(0.0, 1.0, textureLoad(post_depth, q, 0) >= 0.9999) * decay;
            decay *= 0.95;
        }
        let falloff = clamp(1.0 - length(uv - sun) * 0.9, 0.0, 1.0);
        out += post_params.fog.rgb * (acc / 32.0) * strength * falloff * post_params.shafts.w;
    }
    return out;
}

// Stage atmosphere fog (Cinema 43): integrates density along the view ray to the depth
// buffer point, 16 midpoint steps after the start distance, with exponential height falloff.
fn apply_stage_fog(uv: vec2<f32>, color: vec3<f32>) -> vec3<f32> {
    let dims_i = vec2<i32>(textureDimensions(post_depth));
    let max_c = max(dims_i - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let px = clamp(vec2<i32>(uv * vec2<f32>(dims_i)), vec2<i32>(0, 0), max_c);
    let raw = textureLoad(post_depth, px, 0);
    let h = post_params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, min(raw, 0.99999), 1.0);
    let p = h.xyz / h.w;
    let eye = post_params.eye.xyz;
    var dist = length(p - eye);
    let dir = (p - eye) / max(dist, 0.00001);
    if (raw >= 0.9999) {
        dist = max(post_params.planes.y, 1.0);
    }
    let shape = post_params.stage_fog_shape;
    let len = dist - shape.x;
    if (len <= 0.0) {
        return color;
    }
    let step = len / 16.0;
    let from_y = eye.y + dir.y * shape.x;
    var optical = 0.0;
    for (var i = 0; i < 16; i++) {
        var d = post_params.stage_fog.w;
        if (shape.z > 0.0) {
            let y = from_y + dir.y * step * (f32(i) + 0.5);
            d = d * exp(clamp(-shape.z * (y - shape.y), -30.0, 30.0));
        }
        optical += d * step;
    }
    let opacity = min(1.0 - exp(-optical), shape.w);
    return mix(color, post_params.stage_fog.rgb, opacity);
}

@fragment
fn fs_composite(in: PostOut) -> @location(0) vec4<f32> {
    let centered = in.uv - vec2<f32>(0.5);
    let ssao_raw = compute_ssao(in.uv, in.clip_position.xy);
    let ssao = mix(1.0, ssao_raw, clamp(post_params.tone.z, 0.0, 1.5));
    let ca_strength = clamp(post_params.fx.z, 0.0, 0.025);
    var scene = apply_cinematic_dof(in.uv, in.clip_position.xy, sample_fxaa_hdr(in.uv)) * ssao;
    if (ca_strength > 0.00005) {
        let ca_off = centered * ca_strength;
        let r_ch = textureSample(post_tex_a, post_sampler, clamp(in.uv + ca_off, vec2<f32>(0.0), vec2<f32>(1.0))).r;
        let b_ch = textureSample(post_tex_a, post_sampler, clamp(in.uv - ca_off, vec2<f32>(0.0), vec2<f32>(1.0))).b;
        scene = vec3<f32>(r_ch * ssao, scene.g, b_ch * ssao);
    }
    let bloom = textureSample(post_tex_b, post_sampler, in.uv).rgb;
    var hdr = scene + bloom * max(post_params.tone.y, 0.0);
    if (post_params.fog.w > 0.0 || post_params.shafts.z > 0.0) {
        hdr = apply_cinematic_fog(in.uv, hdr);
    }
    if (post_params.stage_fog.w > 0.0) {
        hdr = apply_stage_fog(in.uv, hdr);
    }

    // Live Exposure + ACES Filmic Tone Mapping
    hdr = hdr * max(post_params.tone.x, 0.1);
    hdr = (hdr * (2.51 * hdr + 0.03)) / (hdr * (2.43 * hdr + 0.59) + 0.14);
    hdr = clamp(hdr, vec3<f32>(0.0), vec3<f32>(1.0));

    // Live Color Grading: Contrast + Saturation + Cinematic Vignette
    let contrast = clamp(post_params.fx.y, 0.6, 1.6);
    hdr = clamp((hdr - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
    let luma = dot(hdr, vec3<f32>(0.2126, 0.7152, 0.0722));
    hdr = clamp(mix(vec3<f32>(luma), hdr, clamp(post_params.tone.w, 0.0, 2.0)), vec3<f32>(0.0), vec3<f32>(1.0));

    // Optional look: trilinear lookup in the baked 3D LUT, sampled at texel centers.
    if (post_params.grade.x > 0.0) {
        let n = max(post_params.grade.y, 2.0);
        let coord = hdr * ((n - 1.0) / n) + vec3<f32>(0.5 / n);
        let graded = textureSampleLevel(post_lut, post_sampler, coord, 0.0).rgb;
        hdr = mix(hdr, graded, clamp(post_params.grade.x, 0.0, 1.0));
    }

    let vig = 1.0 - dot(centered, centered) * clamp(post_params.fx.x, 0.0, 1.2);
    return vec4<f32>(hdr * vig, 1.0);
}
