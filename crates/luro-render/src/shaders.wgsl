// Luro Engine v0.5 AAA Shader Suite:
// - Automatic GPU Instancing via Instance Vertex Buffer (locations 4..9)
// - 3-Cascade Shadow Maps (CSM) using texture_depth_2d_array + PCF Soft Filtering
// - Physical Procedural Skybox (Rayleigh/Mie scatter, sun disc, night stars)
// - Stylized PBR + Normal Maps + Hemispheric/Specular IBL + 8 Point Lights + Animated Water
// - Additive 3D Particles VFX + Debug Grid, Interactive Gizmos & Sims Placement Ring
// - Real Depth-Buffer Screen-Space Ambient Occlusion (SSAO) + HDR Bloom + ACES Filmic Composite

struct PointLight {
    pos_radius: vec4<f32>,      // xyz = world position, w = radius
    color_intensity: vec4<f32>, // rgb = color, w = intensity
};

struct FrameUniforms {
    view_proj: mat4x4<f32>,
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
    // x = point_light_count, y = debug_mode (0=Lit, 1=Unlit, 2=Normals, 3=Shadows, 4=ShadowCascades), z = bloom_strength, w = shadow_enabled
    render_flags: vec4<f32>,
    // x = csm_split0, y = csm_split1, z = csm_split2, w = ssao_strength
    csm_params: vec4<f32>,
    point_lights: array<PointLight, 16>,
};

struct ShadowCascadeUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(0) @binding(1)
var shadow_map: texture_depth_2d_array;

@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

@group(1) @binding(0)
var base_tex: texture_2d<f32>;

@group(1) @binding(1)
var normal_tex: texture_2d<f32>;

@group(1) @binding(2)
var base_sampler: sampler;

struct InstanceIn {
    @location(4) model_c0: vec4<f32>,
    @location(5) model_c1: vec4<f32>,
    @location(6) model_c2: vec4<f32>,
    @location(7) model_c3: vec4<f32>,
    @location(8) base_color: vec4<f32>,
    // x = metallic, y = roughness, z = selected (0/1), w = surface_mode (0=Lit PBR, 1=Unlit 2D, 2=Emissive HDR, 3=Animated Water)
    @location(9) material_flags: vec4<f32>,
};

fn build_model_matrix(inst: InstanceIn) -> mat4x4<f32> {
    return mat4x4<f32>(inst.model_c0, inst.model_c1, inst.model_c2, inst.model_c3);
}

// ============================================================================
// PASS 0: Instanced 3-Cascade Directional Shadow Map Depth Pass
// ============================================================================

@group(0) @binding(0)
var<uniform> shadow_cascade: ShadowCascadeUniform;

struct ShadowIn {
    @location(0) position: vec3<f32>,
};

@vertex
fn vs_shadow(in: ShadowIn, inst: InstanceIn) -> @builtin(position) vec4<f32> {
    let model = build_model_matrix(inst);
    let world = model * vec4<f32>(in.position, 1.0);
    return shadow_cascade.light_view_proj * world;
}

// ============================================================================
// PASS 1A: Physical Procedural Skybox + Sun Scattering + Night Stars
// ============================================================================

struct SkyOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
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
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, p.y * 0.5 + 0.5);
    return out;
}

fn sample_sky_ibl(dir: vec3<f32>) -> vec3<f32> {
    let horizon = frame.fog_params.rgb;
    let zenith = frame.sky_params.rgb;
    let ground = frame.ambient_color.rgb * 0.65 + vec3<f32>(0.04, 0.05, 0.06);
    let sun_dir = normalize(-frame.light_dir.xyz);

    if (dir.y >= 0.0) {
        let elev = pow(clamp(dir.y, 0.0, 1.0), 0.58);
        var sky = mix(horizon, zenith, elev);
        let sun_cos = max(dot(dir, sun_dir), 0.0);
        let mie = pow(sun_cos, 10.0) * 0.38 + pow(sun_cos, 140.0) * 1.85;
        sky += frame.light_color.rgb * mie * 0.62;
        return sky;
    } else {
        let below = clamp(-dir.y * 2.2, 0.0, 1.0);
        return mix(horizon * 0.72, ground, below);
    }
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let t = clamp(in.uv.y, 0.0, 1.0);
    let horizon = frame.fog_params.rgb;
    let zenith = frame.sky_params.rgb;
    let ground_haze = horizon * 0.48;

    let elev = (t - 0.44) / 0.56;
    let az = (in.uv.x - 0.5) * 2.2;
    let approx_dir = normalize(vec3<f32>(az, elev, -1.0));
    let sun_dir = normalize(-frame.light_dir.xyz);

    var col: vec3<f32>;
    if (t > 0.44) {
        let sky_t = pow(clamp(elev, 0.0, 1.0), 0.68);
        col = mix(horizon, zenith, sky_t);

        let horizon_glow = exp(-abs(elev) * 4.2) * 0.22;
        col += frame.light_color.rgb * horizon_glow * 0.45;

        let sun_uv = vec2<f32>(clamp(0.5 + sun_dir.x * 0.42, 0.12, 0.88), clamp(0.50 + sun_dir.y * 0.42, 0.50, 0.92));
        let d = length(in.uv - sun_uv);
        let sun_glow = exp(-d * 6.5) * 0.55 + exp(-d * 42.0) * 1.9;
        col += frame.light_color.rgb * sun_glow * 0.58;

        let night_factor = clamp(1.0 - (zenith.r + zenith.g + zenith.b) * 1.6, 0.0, 1.0);
        if (night_factor > 0.15) {
            let cell = floor(in.uv * vec2<f32>(220.0, 120.0));
            let h = fract(sin(dot(cell, vec2<f32>(127.1, 311.7))) * 43758.5453);
            if (h > 0.992) {
                let twinkle = 0.55 + 0.45 * sin(frame.sky_params.w * 3.0 + h * 100.0);
                col += vec3<f32>(0.85, 0.92, 1.0) * night_factor * sky_t * twinkle * 1.25;
            }
        }
        col += vec3<f32>(0.02, 0.04, 0.07) * max(approx_dir.y, 0.0) * (1.0 - night_factor);
    } else {
        let low_t = clamp(t / 0.44, 0.0, 1.0);
        col = mix(ground_haze, horizon, low_t);
    }
    return vec4<f32>(col, 1.0);
}

// ============================================================================
// PASS 1B: Instanced PBR Lit Mesh + 3-Cascade PCF Shadows + IBL + Point Lights + Water
// ============================================================================

struct MeshVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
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
    if (surface_mode > 2.5) {
        let t = frame.sky_params.w;
        local_pos.y += sin(local_pos.x * 16.0 + t * 2.2) * 0.015 + cos(local_pos.z * 14.0 - t * 1.8) * 0.015;
    }
    let world = model * vec4<f32>(local_pos, 1.0);
    out.clip_position = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = (model * vec4<f32>(in.normal, 0.0)).xyz;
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

fn sample_cascade_pcf(world_pos: vec3<f32>, normal: vec3<f32>, layer: i32, lvp: mat4x4<f32>, bias: f32) -> vec2<f32> {
    let biased_pos = world_pos + normal * (0.045 + f32(layer) * 0.035);
    let light_clip = lvp * vec4<f32>(biased_pos, 1.0);
    let proj = light_clip.xyz / max(light_clip.w, 1e-5);
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);

    let inside = uv.x >= 0.02 && uv.x <= 0.98 && uv.y >= 0.02 && uv.y <= 0.98 && proj.z >= 0.0 && proj.z <= 1.0;
    let texel = 1.0 / 1024.0;
    let depth = proj.z - bias;
    var vis = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let off = vec2<f32>(f32(x), f32(y)) * texel * 1.35;
            vis += textureSampleCompare(shadow_map, shadow_sampler, clamp(uv + off, vec2<f32>(0.0), vec2<f32>(1.0)), layer, depth);
        }
    }
    return vec2<f32>(vis / 9.0, select(0.0, 1.0, inside));
}

// Returns vec2(visibility, selected_cascade_index 0..2)
fn sample_csm_shadow(world_pos: vec3<f32>, normal: vec3<f32>) -> vec2<f32> {
    if (frame.render_flags.w < 0.5) {
        return vec2<f32>(1.0, 0.0);
    }
    let c0 = sample_cascade_pcf(world_pos, normal, 0, frame.light_view_proj_0, 0.0009);
    let c1 = sample_cascade_pcf(world_pos, normal, 1, frame.light_view_proj_1, 0.0014);
    let c2 = sample_cascade_pcf(world_pos, normal, 2, frame.light_view_proj_2, 0.0022);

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

@fragment
fn fs_mesh(in: MeshVertexOut) -> @location(0) vec4<f32> {
    let tex_sample = textureSample(base_tex, base_sampler, in.uv);
    let map_sample = textureSample(normal_tex, base_sampler, in.uv).xyz * 2.0 - vec3<f32>(1.0);
    let albedo = tex_sample * in.base_color * in.color;
    if (albedo.a < 0.02) {
        discard;
    }

    let selected = in.material_flags.z;
    let surface_mode = in.material_flags.w;
    let debug_mode = i32(frame.render_flags.y + 0.5);

    let geom_n = normalize(in.world_normal);
    let n = perturb_normal(geom_n, in.world_pos, in.uv, mix(vec3<f32>(0.0, 0.0, 1.0), map_sample, 0.55));
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l = normalize(-frame.light_dir.xyz);

    if (debug_mode == 1) {
        return vec4<f32>(albedo.rgb, albedo.a);
    }
    if (debug_mode == 2) {
        return vec4<f32>(n * 0.5 + vec3<f32>(0.5), 1.0);
    }

    var final_rgb: vec3<f32>;
    var out_alpha = albedo.a;

    if (surface_mode > 0.5 && surface_mode < 1.5) {
        final_rgb = albedo.rgb;
    } else if (surface_mode > 2.5) {
        let t = frame.sky_params.w;
        let wave_x = cos(in.world_pos.x * 1.8 + t * 2.1) * 0.08 + sin(in.world_pos.z * 2.4 - t * 1.7) * 0.06;
        let wave_z = sin(in.world_pos.z * 1.9 + t * 1.9) * 0.08;
        let wn = normalize(vec3<f32>(wave_x, 1.0, wave_z));
        let fresnel = pow(1.0 - clamp(dot(wn, v), 0.0, 1.0), 3.2);
        let refl_col = sample_sky_ibl(reflect(-v, wn));
        let h = normalize(l + v);
        let glint = pow(max(dot(wn, h), 0.0), 96.0) * 2.6;
        let deep = vec3<f32>(0.04, 0.24, 0.38);
        let shallow = vec3<f32>(0.10, 0.56, 0.68);
        let foam = smoothstep(0.65, 0.92, sin(in.world_pos.x * 3.0 + t) * cos(in.world_pos.z * 3.0 - t * 0.8) * 0.5 + 0.5) * 0.22;
        final_rgb = mix(mix(deep, shallow, 0.45), refl_col * 1.08, fresnel * 0.78)
            + frame.light_color.rgb * glint
            + vec3<f32>(foam);
        out_alpha = 0.86;
    } else {
        let csm = sample_csm_shadow(in.world_pos, geom_n);
        let shadow = csm.x;
        let cascade_id = csm.y;
        if (debug_mode == 3) {
            return vec4<f32>(vec3<f32>(shadow), 1.0);
        }
        if (debug_mode == 4) {
            var tint = vec3<f32>(0.22, 0.92, 0.45); // Cascade 0 (near, crisp)
            if (cascade_id > 1.5) {
                tint = vec3<f32>(0.28, 0.55, 0.98); // Cascade 2 (far)
            } else if (cascade_id > 0.5) {
                tint = vec3<f32>(0.98, 0.82, 0.24); // Cascade 1 (mid)
            }
            return vec4<f32>(tint * (0.45 + 0.55 * shadow), 1.0);
        }

        let metallic = clamp(in.material_flags.x, 0.0, 1.0);
        let roughness = clamp(in.material_flags.y, 0.05, 1.0);

        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let sky_gi = mix(vec3<f32>(0.24, 0.32, 0.46), frame.sky_params.rgb * 0.95 + vec3<f32>(0.14), 0.68);
        let ground_gi = frame.ambient_color.rgb * 0.75 + vec3<f32>(0.06, 0.07, 0.09);
        let ambient = mix(ground_gi, sky_gi, hemi);

        let f0 = mix(vec3<f32>(0.04), albedo.rgb, metallic);
        let ndotv = clamp(dot(n, v), 0.0, 1.0);
        let fresnel_ibl = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - ndotv, 4.0);
        let ibl_spec = sample_sky_ibl(reflect(-v, n)) * fresnel_ibl * (1.0 - roughness * 0.78) * 0.55;

        let h = normalize(l + v);
        let ndotl = max(dot(n, l), 0.0);
        let diffuse = albedo.rgb * (1.0 - metallic * 0.65) * frame.light_color.rgb * frame.light_color.w * ndotl * shadow;

        let shininess = mix(160.0, 10.0, roughness * roughness);
        let spec_strength = mix(0.24, 1.0, metallic);
        let spec = pow(max(dot(n, h), 0.0), shininess) * spec_strength * shadow;
        let spec_tint = mix(vec3<f32>(1.0), albedo.rgb, metallic);
        let specular = spec_tint * frame.light_color.rgb * spec * (0.35 + 0.65 * ndotl);

        var point_contrib = vec3<f32>(0.0);
        let pl_count = min(i32(frame.render_flags.x + 0.5), 16);
        for (var i = 0; i < pl_count; i++) {
            let pl = frame.point_lights[i];
            let to_light = pl.pos_radius.xyz - in.world_pos;
            let dist = length(to_light);
            let radius = max(pl.pos_radius.w, 0.1);
            if (dist < radius) {
                let atten = pow(clamp(1.0 - dist / radius, 0.0, 1.0), 2.0);
                let pl_dir = to_light / max(dist, 1e-4);
                let pl_ndotl = max(dot(n, pl_dir), 0.0);
                let pl_h = normalize(pl_dir + v);
                let pl_spec = pow(max(dot(n, pl_h), 0.0), shininess * 0.5) * 0.45;
                point_contrib += (albedo.rgb * pl_ndotl + spec_tint * pl_spec) * pl.color_intensity.rgb * pl.color_intensity.w * atten;
            }
        }

        let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 3.0) * 0.16 * frame.fog_params.rgb;
        let ao = clamp(0.72 + 0.28 * clamp(in.world_pos.y * 0.65, 0.0, 1.0), 0.72, 1.0);

        final_rgb = (albedo.rgb * ambient + diffuse) * ao + specular + ibl_spec * ao + point_contrib + rim;

        if (surface_mode > 1.5 && surface_mode < 2.5) {
            let pulse = 0.85 + 0.18 * sin(frame.sky_params.w * 3.5);
            final_rgb += albedo.rgb * 1.45 * pulse;
        }

        let fog_density = frame.fog_params.w;
        if (fog_density > 0.0001) {
            let dist = length(frame.camera_pos.xyz - in.world_pos);
            let fog_factor = 1.0 - exp(-pow(dist * fog_density, 1.65));
            final_rgb = mix(final_rgb, frame.fog_params.rgb, clamp(fog_factor, 0.0, 0.90));
        }
    }

    if (selected > 0.5) {
        let rim = pow(1.0 - clamp(abs(dot(geom_n, v)), 0.0, 1.0), 1.7);
        let pulse = 0.80 + 0.20 * sin(frame.sky_params.w * 6.0);
        final_rgb = mix(final_rgb, vec3<f32>(1.4, 1.1, 0.28), (0.14 + 0.55 * rim) * pulse);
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
    let glow = smoothstep(0.5, 0.0, d);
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
// PASS 2 & 3: HDR Post-Processing (Bloom + Depth-Buffer SSAO + ACES Composite)
// ============================================================================

@group(0) @binding(0)
var post_tex_a: texture_2d<f32>;

@group(0) @binding(1)
var post_tex_b: texture_2d<f32>;

@group(0) @binding(2)
var post_sampler: sampler;

@group(0) @binding(3)
var post_depth: texture_depth_2d;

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
    let bright = max(luma - 0.92, 0.0) / max(luma, 0.001);
    return vec4<f32>(hdr * bright, 1.0);
}

@fragment
fn fs_bloom_blur_h(in: PostOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(post_tex_a));
    let step = vec2<f32>(1.6 / max(dims.x, 1.0), 0.0);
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
    let step = vec2<f32>(0.0, 1.6 / max(dims.y, 1.0));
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

fn compute_ssao(uv: vec2<f32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(post_depth));
    let max_coord = max(dims - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let center_px = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0, 0), max_coord);
    let raw_d = textureLoad(post_depth, center_px, 0);
    if (raw_d >= 0.999) {
        return 1.0;
    }
    let center_z = linearize_depth(raw_d);
    let offsets = array<vec2<i32>, 8>(
        vec2<i32>(3, 0),
        vec2<i32>(-3, 0),
        vec2<i32>(0, 3),
        vec2<i32>(0, -3),
        vec2<i32>(5, 5),
        vec2<i32>(-5, 5),
        vec2<i32>(5, -5),
        vec2<i32>(-5, -5),
    );
    var occ = 0.0;
    for (var i = 0; i < 8; i++) {
        let sc = clamp(center_px + offsets[i], vec2<i32>(0, 0), max_coord);
        let sample_z = linearize_depth(textureLoad(post_depth, sc, 0));
        let diff = center_z - sample_z;
        if (diff > 0.06 && diff < 1.35) {
            occ += smoothstep(1.35, 0.06, diff);
        }
    }
    return clamp(1.0 - (occ / 8.0) * 0.42, 0.58, 1.0);
}

@fragment
fn fs_composite(in: PostOut) -> @location(0) vec4<f32> {
    let ssao = compute_ssao(in.uv);
    let scene = textureSample(post_tex_a, post_sampler, in.uv).rgb * ssao;
    let bloom = textureSample(post_tex_b, post_sampler, in.uv).rgb;
    var hdr = scene + bloom * 0.65;

    // ACES Filmic Tone Mapping
    hdr = (hdr * (2.51 * hdr + 0.03)) / (hdr * (2.43 * hdr + 0.59) + 0.14);
    hdr = clamp(hdr, vec3<f32>(0.0), vec3<f32>(1.0));

    // Subtle cinematic edge vignette
    let centered = in.uv - vec2<f32>(0.5);
    let vig = 1.0 - dot(centered, centered) * 0.34;
    return vec4<f32>(hdr * vig, 1.0);
}
