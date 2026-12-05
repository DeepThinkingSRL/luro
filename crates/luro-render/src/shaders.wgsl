// Luro Engine — Stylized PBR + Atmospheric Sky/Fog + Ground Detail + Debug Line/Gizmo Shader

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient_color: vec4<f32>,
    // xyz = fog/horizon color, w = fog density (0 in 2D)
    fog_params: vec4<f32>,
    // xyz = zenith sky color, w = time in seconds
    sky_params: vec4<f32>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    // x = metallic, y = roughness, z = selected (0 or 1), w = mode (0 = lit 3D, 1 = unlit 2D sprite, 2 = emissive glow)
    material_flags: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(1) @binding(0)
var<uniform> obj: ObjectUniforms;

@group(2) @binding(0)
var base_tex: texture_2d<f32>;

@group(2) @binding(1)
var base_sampler: sampler;

// --- Fullscreen Atmospheric Sky Gradient Pass ---

struct SkyVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) idx: u32) -> SkyVertexOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var out: SkyVertexOut;
    let p = pos[idx];
    out.clip_position = vec4<f32>(p, 0.9999, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, p.y * 0.5 + 0.5);
    return out;
}

@fragment
fn fs_sky(in: SkyVertexOut) -> @location(0) vec4<f32> {
    let t = clamp(in.uv.y, 0.0, 1.0);
    let horizon = frame.fog_params.rgb;
    let zenith = frame.sky_params.rgb;
    let ground_haze = horizon * 0.62;

    var col: vec3<f32>;
    if (t > 0.45) {
        let sky_t = pow(clamp((t - 0.45) / 0.55, 0.0, 1.0), 0.72);
        col = mix(horizon, zenith, sky_t);
    } else {
        let low_t = clamp(t / 0.45, 0.0, 1.0);
        col = mix(ground_haze, horizon, low_t);
    }
    return vec4<f32>(col, 1.0);
}

// --- Unified 3D Stylized PBR & 2D Sprite Pass ---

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
    let world = obj.model * vec4<f32>(in.position, 1.0);
    out.clip_position = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = (obj.model * vec4<f32>(in.normal, 0.0)).xyz;
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_mesh(in: MeshVertexOut) -> @location(0) vec4<f32> {
    let tex_sample = textureSample(base_tex, base_sampler, in.uv);
    var albedo = tex_sample * obj.base_color * in.color;
    if (albedo.a < 0.02) {
        discard;
    }

    let selected = obj.material_flags.z;
    let mode = obj.material_flags.w;

    var final_rgb: vec3<f32>;
    if (mode > 0.5 && mode < 1.5) {
        // Unlit 2D Sprite
        final_rgb = albedo.rgb;
    } else {
        let n = normalize(in.world_normal);
        let l = normalize(-frame.light_dir.xyz);
        let v = normalize(frame.camera_pos.xyz - in.world_pos);
        let h = normalize(l + v);

        let metallic = clamp(obj.material_flags.x, 0.0, 1.0);
        let roughness = clamp(obj.material_flags.y, 0.05, 1.0);

        // Subtle procedural world-space micro-variation on upward ground surfaces
        if (n.y > 0.85 && in.world_pos.y < 1.5) {
            let checker = sin(in.world_pos.x * 1.4) * sin(in.world_pos.z * 1.4);
            let micro = 0.96 + 0.04 * checker;
            albedo = vec4<f32>(albedo.rgb * micro, albedo.a);
        }

        // Hemisphere GI (sky + bounce ground)
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let sky_gi = mix(vec3<f32>(0.26, 0.34, 0.48), frame.sky_params.rgb * 0.85 + vec3<f32>(0.18), 0.65);
        let ground_gi = frame.ambient_color.rgb * 0.7 + vec3<f32>(0.08, 0.09, 0.11);
        let ambient = mix(ground_gi, sky_gi, hemi);

        // Key directional sunlight with soft stylized wrap
        let ndotl_raw = dot(n, l);
        let ndotl = max(ndotl_raw, 0.0);
        let wrap = clamp((ndotl_raw + 0.28) / 1.28, 0.0, 1.0);
        let diffuse = albedo.rgb * (1.0 - metallic * 0.6) * frame.light_color.rgb * frame.light_color.w * mix(wrap, ndotl, 0.65);

        // Cool back-fill bounce light for crisp 3D volume separation
        let fill_dir = normalize(vec3<f32>(frame.light_dir.x, -0.3, -frame.light_dir.z));
        let fill = max(dot(n, fill_dir), 0.0) * 0.22 * frame.fog_params.rgb * albedo.rgb;

        // Specular highlight
        let shininess = mix(140.0, 10.0, roughness * roughness);
        let spec_strength = mix(0.22, 1.0, metallic);
        let spec = pow(max(dot(n, h), 0.0), shininess) * spec_strength;
        let spec_tint = mix(vec3<f32>(1.0), albedo.rgb, metallic);
        let specular = spec_tint * frame.light_color.rgb * spec * (0.35 + 0.65 * ndotl);

        // Subtle fresnel rim light
        let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 3.0) * 0.18 * frame.fog_params.rgb;

        // Soft ground contact darkening for grounded realism
        let ao = clamp(0.76 + 0.24 * clamp(in.world_pos.y * 0.8, 0.0, 1.0), 0.76, 1.0);

        final_rgb = (albedo.rgb * ambient + diffuse + fill) * ao + specular + rim;

        // Emissive crystal/beacon glow boost
        if (mode > 1.5) {
            let pulse = 0.85 + 0.15 * sin(frame.sky_params.w * 3.5);
            final_rgb += albedo.rgb * 0.55 * pulse;
        }

        // Atmospheric distance fog
        let fog_density = frame.fog_params.w;
        if (fog_density > 0.0001) {
            let dist = length(frame.camera_pos.xyz - in.world_pos);
            let fog_factor = 1.0 - exp(-pow(dist * fog_density, 1.65));
            final_rgb = mix(final_rgb, frame.fog_params.rgb, clamp(fog_factor, 0.0, 0.92));
        }
    }

    // Golden editor selection highlight
    if (selected > 0.5) {
        let n = normalize(in.world_normal);
        let v = normalize(frame.camera_pos.xyz - in.world_pos);
        let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 1.8);
        let pulse = 0.82 + 0.18 * sin(frame.sky_params.w * 6.0);
        final_rgb = mix(final_rgb, vec3<f32>(1.0, 0.84, 0.24), (0.16 + 0.55 * rim) * pulse);
    }

    // ACES-inspired filmic curve for rich colors
    final_rgb = (final_rgb * (2.51 * final_rgb + 0.03)) / (final_rgb * (2.43 * final_rgb + 0.59) + 0.14);
    final_rgb = clamp(final_rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(final_rgb, albedo.a);
}

// --- Debug Line / Grid / Gizmo Pipeline ---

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
