// Luro Engine v0.3 AAA Shader Suite:
// - 2048x2048 Directional PCF Soft Shadow Map pass (vs_shadow)
// - Atmospheric Sky Dome with Sun Disc & Horizon Scatter (vs_sky / fs_sky)
// - Stylized PBR + Normal Maps + 8 Dynamic Point Lights + Animated Water + Emissive HDR (vs_mesh / fs_mesh)
// - Additive 3D Particles VFX (vs_particle / fs_particle)
// - HDR Bloom Extract, Separable Gaussian Blur & ACES Filmic Composite (vs_post / fs_*)
// - Debug Grid, Interactive Gizmos & Collider Wireframes (vs_line / fs_line)

struct PointLight {
    pos_radius: vec4<f32>,   // xyz = world position, w = radius
    color_intensity: vec4<f32>, // rgb = color, w = intensity
};

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient_color: vec4<f32>,
    // xyz = fog/horizon color, w = fog density
    fog_params: vec4<f32>,
    // xyz = zenith sky color, w = time in seconds
    sky_params: vec4<f32>,
    // x = point_light_count, y = debug_mode (0=Lit, 1=Unlit, 2=Normals, 3=Shadows), z = bloom_strength, w = shadow_enabled
    render_flags: vec4<f32>,
    point_lights: array<PointLight, 8>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    // x = metallic, y = roughness, z = selected (0/1), w = surface_mode (0=Lit PBR, 1=Unlit 2D, 2=Emissive HDR, 3=Animated Water)
    material_flags: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(0) @binding(1)
var shadow_map: texture_depth_2d;

@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

@group(1) @binding(0)
var<uniform> obj: ObjectUniforms;

@group(2) @binding(0)
var base_tex: texture_2d<f32>;

@group(2) @binding(1)
var normal_tex: texture_2d<f32>;

@group(2) @binding(2)
var base_sampler: sampler;

// ============================================================================
// PASS 0: Directional Shadow Map Depth Pass
// ============================================================================

struct ShadowIn {
    @location(0) position: vec3<f32>,
};

@vertex
fn vs_shadow(in: ShadowIn) -> @builtin(position) vec4<f32> {
    let world = obj.model * vec4<f32>(in.position, 1.0);
    return frame.light_view_proj * world;
}

// ============================================================================
// PASS 1A: Atmospheric Sky Gradient + Sun Disc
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

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let t = clamp(in.uv.y, 0.0, 1.0);
    let horizon = frame.fog_params.rgb;
    let zenith = frame.sky_params.rgb;
    let ground_haze = horizon * 0.52;

    var col: vec3<f32>;
    if (t > 0.44) {
        let sky_t = pow(clamp((t - 0.44) / 0.56, 0.0, 1.0), 0.72);
        col = mix(horizon, zenith, sky_t);
        // Subtle sun glow on upper right sky
        let sun_uv = vec2<f32>(0.76, 0.78);
        let d = length(in.uv - sun_uv);
        let sun_glow = exp(-d * 7.5) * 0.55 + exp(-d * 38.0) * 1.6;
        col += frame.light_color.rgb * sun_glow * 0.55;
    } else {
        let low_t = clamp(t / 0.44, 0.0, 1.0);
        col = mix(ground_haze, horizon, low_t);
    }
    return vec4<f32>(col, 1.0);
}

// ============================================================================
// PASS 1B: PBR Lit Mesh + Soft PCF Shadows + Normal Mapping + Point Lights + Water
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
};

@vertex
fn vs_mesh(in: MeshVertexIn) -> MeshVertexOut {
    var out: MeshVertexOut;
    var local_pos = in.position;
    let surface_mode = obj.material_flags.w;
    // Animated stylized water wave displacement
    if (surface_mode > 2.5) {
        let t = frame.sky_params.w;
        local_pos.y += sin(local_pos.x * 16.0 + t * 2.2) * 0.015 + cos(local_pos.z * 14.0 - t * 1.8) * 0.015;
    }
    let world = obj.model * vec4<f32>(local_pos, 1.0);
    out.clip_position = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = (obj.model * vec4<f32>(in.normal, 0.0)).xyz;
    out.uv = in.uv;
    out.color = in.color;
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

fn sample_pcf_shadow(world_pos: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (frame.render_flags.w < 0.5) {
        return 1.0;
    }
    let biased_pos = world_pos + normal * 0.06;
    let light_clip = frame.light_view_proj * vec4<f32>(biased_pos, 1.0);
    let proj = light_clip.xyz / max(light_clip.w, 1e-5);
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);

    if (uv.x < 0.01 || uv.x > 0.99 || uv.y < 0.01 || uv.y > 0.99 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }

    let texel = 1.0 / 2048.0;
    let depth = proj.z - 0.0012;
    var vis = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let off = vec2<f32>(f32(x), f32(y)) * texel * 1.4;
            vis += textureSampleCompare(shadow_map, shadow_sampler, uv + off, depth);
        }
    }
    return vis / 9.0;
}

@fragment
fn fs_mesh(in: MeshVertexOut) -> @location(0) vec4<f32> {
    let tex_sample = textureSample(base_tex, base_sampler, in.uv);
    let map_sample = textureSample(normal_tex, base_sampler, in.uv).xyz * 2.0 - vec3<f32>(1.0);
    let albedo = tex_sample * obj.base_color * in.color;
    if (albedo.a < 0.02) {
        discard;
    }

    let selected = obj.material_flags.z;
    let surface_mode = obj.material_flags.w;
    let debug_mode = i32(frame.render_flags.y + 0.5);

    let geom_n = normalize(in.world_normal);
    var n = perturb_normal(geom_n, in.world_pos, in.uv, mix(vec3<f32>(0.0, 0.0, 1.0), map_sample, 0.55));
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l = normalize(-frame.light_dir.xyz);

    // Viewport Debug Render Modes
    if (debug_mode == 1) {
        return vec4<f32>(albedo.rgb, albedo.a);
    }
    if (debug_mode == 2) {
        return vec4<f32>(n * 0.5 + vec3<f32>(0.5), 1.0);
    }

    var final_rgb: vec3<f32>;
    var out_alpha = albedo.a;

    if (surface_mode > 0.5 && surface_mode < 1.5) {
        // 2D Unlit Sprite
        final_rgb = albedo.rgb;
    } else if (surface_mode > 2.5) {
        // Stylized Animated Water with Fresnel Sky Reflection + Sun Glint + Shoreline Foam
        let t = frame.sky_params.w;
        let wave_x = cos(in.world_pos.x * 1.8 + t * 2.1) * 0.08 + sin(in.world_pos.z * 2.4 - t * 1.7) * 0.06;
        let wave_z = sin(in.world_pos.z * 1.9 + t * 1.9) * 0.08;
        let wn = normalize(vec3<f32>(wave_x, 1.0, wave_z));
        let fresnel = pow(1.0 - clamp(dot(wn, v), 0.0, 1.0), 3.2);
        let h = normalize(l + v);
        let glint = pow(max(dot(wn, h), 0.0), 96.0) * 2.6;
        let deep = vec3<f32>(0.04, 0.24, 0.38);
        let shallow = vec3<f32>(0.10, 0.56, 0.68);
        let foam = smoothstep(0.65, 0.92, sin(in.world_pos.x * 3.0 + t) * cos(in.world_pos.z * 3.0 - t * 0.8) * 0.5 + 0.5) * 0.22;
        final_rgb = mix(mix(deep, shallow, 0.45), frame.fog_params.rgb * 1.1, fresnel * 0.72)
            + frame.light_color.rgb * glint
            + vec3<f32>(foam);
        out_alpha = 0.86;
    } else {
        let shadow = sample_pcf_shadow(in.world_pos, geom_n);
        if (debug_mode == 3) {
            return vec4<f32>(vec3<f32>(shadow), 1.0);
        }

        let metallic = clamp(obj.material_flags.x, 0.0, 1.0);
        let roughness = clamp(obj.material_flags.y, 0.05, 1.0);

        // Hemisphere GI
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let sky_gi = mix(vec3<f32>(0.24, 0.32, 0.46), frame.sky_params.rgb * 0.9 + vec3<f32>(0.16), 0.65);
        let ground_gi = frame.ambient_color.rgb * 0.75 + vec3<f32>(0.06, 0.07, 0.09);
        let ambient = mix(ground_gi, sky_gi, hemi);

        // Key Sun Direct Light + Soft Shadow
        let h = normalize(l + v);
        let ndotl = max(dot(n, l), 0.0);
        let diffuse = albedo.rgb * (1.0 - metallic * 0.65) * frame.light_color.rgb * frame.light_color.w * ndotl * shadow;

        let shininess = mix(160.0, 10.0, roughness * roughness);
        let spec_strength = mix(0.24, 1.0, metallic);
        let spec = pow(max(dot(n, h), 0.0), shininess) * spec_strength * shadow;
        let spec_tint = mix(vec3<f32>(1.0), albedo.rgb, metallic);
        let specular = spec_tint * frame.light_color.rgb * spec * (0.35 + 0.65 * ndotl);

        // Dynamic Point Lights (up to 8 real-time point lights!)
        var point_contrib = vec3<f32>(0.0);
        let pl_count = min(i32(frame.render_flags.x + 0.5), 8);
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

        // Cool back-fill + fresnel rim + soft ground contact AO
        let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 3.0) * 0.16 * frame.fog_params.rgb;
        let ao = clamp(0.76 + 0.24 * clamp(in.world_pos.y * 0.75, 0.0, 1.0), 0.76, 1.0);

        final_rgb = (albedo.rgb * ambient + diffuse) * ao + specular + point_contrib + rim;

        // HDR Emissive Glow (triggers real Bloom post-process!)
        if (surface_mode > 1.5 && surface_mode < 2.5) {
            let pulse = 0.85 + 0.18 * sin(frame.sky_params.w * 3.5);
            final_rgb += albedo.rgb * 1.45 * pulse;
        }

        // Atmospheric distance fog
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
// PASS 1D: Debug Grid, Interactive Gizmos & Colliders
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
// PASS 2: HDR Post-Processing (Bloom Extract + Blur + ACES Filmic Composite)
// ============================================================================

@group(0) @binding(0)
var post_tex_a: texture_2d<f32>;

@group(0) @binding(1)
var post_tex_b: texture_2d<f32>;

@group(0) @binding(2)
var post_sampler: sampler;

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

@fragment
fn fs_composite(in: PostOut) -> @location(0) vec4<f32> {
    let scene = textureSample(post_tex_a, post_sampler, in.uv).rgb;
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
