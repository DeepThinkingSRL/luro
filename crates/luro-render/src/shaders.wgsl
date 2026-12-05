// Luro Engine — Unified 2D/3D PBR-Lit Mesh & Sprite Shader + Debug Line/Gizmo Shader

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient_color: vec4<f32>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    // x = metallic, y = roughness, z = selected (0 or 1), w = unlit (0 = lit 3D, 1 = unlit 2D sprite)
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
    // Transform normal (ignoring non-uniform skew for speed; normalized in FS)
    out.world_normal = (obj.model * vec4<f32>(in.normal, 0.0)).xyz;
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_mesh(in: MeshVertexOut) -> @location(0) vec4<f32> {
    let tex_sample = textureSample(base_tex, base_sampler, in.uv);
    let albedo = tex_sample * obj.base_color * in.color;
    if (albedo.a < 0.02) {
        discard;
    }

    let selected = obj.material_flags.z;
    let is_unlit = obj.material_flags.w;

    var final_rgb: vec3<f32>;
    if (is_unlit > 0.5) {
        final_rgb = albedo.rgb;
    } else {
        let n = normalize(in.world_normal);
        let l = normalize(-frame.light_dir.xyz);
        let v = normalize(frame.camera_pos.xyz - in.world_pos);
        let h = normalize(l + v);

        let metallic = clamp(obj.material_flags.x, 0.0, 1.0);
        let roughness = clamp(obj.material_flags.y, 0.05, 1.0);

        // Hemisphere sky/ground ambient lighting
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let sky_col = vec3<f32>(0.36, 0.44, 0.56);
        let ground_col = vec3<f32>(0.14, 0.14, 0.17);
        let ambient = mix(ground_col, sky_col, hemi) * (0.65 + frame.ambient_color.rgb);

        // Diffuse Lambertian + soft wrap light
        let ndotl = max(dot(n, l), 0.0);
        let diffuse = albedo.rgb * (1.0 - metallic * 0.65) * frame.light_color.rgb * frame.light_color.w * ndotl;

        // Blinn-Phong / GGX-inspired specular response
        let shininess = mix(128.0, 8.0, roughness * roughness);
        let spec_strength = mix(0.25, 1.0, metallic);
        let spec = pow(max(dot(n, h), 0.0), shininess) * spec_strength;
        let spec_tint = mix(vec3<f32>(1.0), albedo.rgb, metallic);
        let specular = spec_tint * frame.light_color.rgb * spec * (0.4 + 0.6 * ndotl);

        final_rgb = albedo.rgb * ambient + diffuse + specular;
    }

    // Subtle golden rim highlight when selected in the Editor
    if (selected > 0.5) {
        let n = normalize(in.world_normal);
        let v = normalize(frame.camera_pos.xyz - in.world_pos);
        let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 2.0);
        final_rgb = mix(final_rgb, vec3<f32>(1.0, 0.84, 0.25), 0.18 + 0.55 * rim);
    }

    // Simple Reinhard tone mapping + gamma feel
    final_rgb = final_rgb / (final_rgb + vec3<f32>(1.0));
    final_rgb = pow(final_rgb, vec3<f32>(1.0 / 1.15));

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
