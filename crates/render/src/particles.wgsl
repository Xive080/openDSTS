// Billboards de particulas: cuadrados orientados a la camara (o alargados segun la velocidad), instanciados.
struct U {
    vp: mat4x4<f32>,
    right: vec4<f32>,   // eje X de la camara en mundo (xyz); w = aspecto
    up: vec4<f32>,      // eje Y de la camara en mundo
    eye: vec4<f32>,
    fog: vec4<f32>,     // rgb color, w densidad de altura (ya corregida por ortho_d)
    fogp: vec4<f32>,    // inicio, fin (ya con ortho_d), caida de altura, base
    flags: vec4<u32>,   // x niebla exponencial, y hdr, z tonemap, w niebla activa
};
@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VIn {
    @builtin(vertex_index) vi: u32,
    @location(0) pos_size: vec4<f32>,   // xyz mundo, w tamano (m)
    @location(1) color: vec4<f32>,      // lineal, alfa recta
    @location(2) uv: vec4<f32>,         // u0, v0, u1, v1
    @location(3) vel_rot: vec4<f32>,    // xyz velocidad, w rotacion (rad)
    @location(4) extra: vec4<f32>,      // x alargado, y 1 = disco suave sin textura
};
struct VOut {
    @builtin(position) p: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) q: vec2<f32>,
    @location(3) @interpolate(flat) disc: f32,
    @location(4) wpos: vec3<f32>,
    @location(5) @interpolate(flat) add: f32,
};

// misma curva que shader.wgsl: lleva el color de niebla al espacio previo al tonemap en HDR
fn inv_filmic(c: vec3<f32>) -> vec3<f32> {
    let y = clamp(c, vec3<f32>(0.0), vec3<f32>(0.995));
    let a = 2.43 * y - vec3<f32>(2.51);
    let b = 0.59 * y - vec3<f32>(0.03);
    let cc = 0.14 * y;
    let disc = max(b * b - 4.0 * a * cc, vec3<f32>(0.0));
    return (-b - sqrt(disc)) / (2.0 * a);
}

// factor de niebla (0 = nada, 1 = todo niebla); mismo calculo que el shader principal
fn fog_factor(wpos: vec3<f32>) -> f32 {
    if (u.flags.w == 0u) { return 0.0; }
    let dist = distance(wpos, u.eye.xyz);
    if (u.flags.x != 0u) {
        let k = 3.0 / max(u.fogp.y - u.fogp.x, 1e-3);
        let fd = 1.0 - exp(-max(dist - u.fogp.x, 0.0) * k);
        let fh = (1.0 - exp(-dist * u.fog.w)) * exp(-max(wpos.y - u.fogp.w, 0.0) * u.fogp.z);
        return clamp(1.0 - (1.0 - fd) * (1.0 - fh), 0.0, 1.0);
    }
    let fk = clamp((dist - u.fogp.x) / max(u.fogp.y - u.fogp.x, 1e-3), 0.0, 1.0);
    return fk * fk * (3.0 - 2.0 * fk);
}

@vertex fn vs(i: VIn) -> VOut {
    let c = vec2<f32>(f32(i.vi & 1u), f32((i.vi >> 1u) & 1u)); // tira de 4 vertices
    let q = c * 2.0 - 1.0;
    let size = i.pos_size.w;
    let pos = i.pos_size.xyz;
    var ax = u.right.xyz;   // eje del ancho
    var ay = u.up.xyz;      // eje del alto
    var half_w = size * 0.5;
    var half_h = size * 0.5;
    var stretched = false;
    if (i.extra.x > 0.0) {
        // direccion de la velocidad en pantalla (con el aspecto, para que el angulo sea el real)
        let c0 = u.vp * vec4<f32>(pos, 1.0);
        let c1 = u.vp * vec4<f32>(pos + i.vel_rot.xyz * 0.02, 1.0);
        let n0 = c0.xy / c0.w;
        let n1 = c1.xy / c1.w;
        var d = (n1 - n0) * vec2<f32>(u.right.w, 1.0);
        let l = length(d);
        if (l > 1e-7) {
            d = d / l;
            // el eje largo (ay) va por la velocidad proyectada; el corto (ax) es su perpendicular en el plano de la camara
            let dir = u.right.xyz * d.x + u.up.xyz * d.y;
            let perp = u.right.xyz * (-d.y) + u.up.xyz * d.x;
            ay = dir;
            ax = perp;
            half_h = size * 0.5 * (1.0 + i.extra.x * length(i.vel_rot.xyz));
            stretched = true;
        }
    }
    if (!stretched) {
        let cr = cos(i.vel_rot.w);
        let sr = sin(i.vel_rot.w);
        let r = vec2<f32>(q.x * cr - q.y * sr, q.x * sr + q.y * cr);
        let world = pos + ax * (r.x * half_w) + ay * (r.y * half_h);
        var o: VOut;
        o.p = u.vp * vec4<f32>(world, 1.0);
        o.uv = mix(i.uv.xy, i.uv.zw, vec2<f32>(c.x, 1.0 - c.y));
        o.color = i.color;
        o.q = q;
        o.disc = i.extra.y;
        o.wpos = world;
        o.add = i.extra.z;
        return o;
    }
    let world = pos + ax * (q.x * half_w) + ay * (q.y * half_h);
    var o: VOut;
    o.p = u.vp * vec4<f32>(world, 1.0);
    o.uv = mix(i.uv.xy, i.uv.zw, vec2<f32>(c.x, 1.0 - c.y));
    o.color = i.color;
    o.q = q;
    o.disc = i.extra.y;
    o.wpos = world;
    o.add = i.extra.z;
    return o;
}

fn apply_fog(rgb: vec3<f32>, o: VOut) -> vec3<f32> {
    let fk = fog_factor(o.wpos);
    if (fk <= 0.0) { return rgb; }
    // aditivo: la niebla atenua hacia 0 en vez de teñir; alfa: se mezcla con el color de niebla
    if (o.add > 0.5) { return rgb * (1.0 - fk); }
    let fog_rgb = select(u.fog.rgb, inv_filmic(u.fog.rgb), u.flags.y != 0u && u.flags.z != 0u);
    return mix(rgb, fog_rgb, fk);
}

@fragment fn fs(o: VOut) -> @location(0) vec4<f32> {
    if (o.disc > 0.5) {
        let r = length(o.q);
        let a = 1.0 - smoothstep(0.0, 1.0, r);
        return vec4<f32>(apply_fog(o.color.rgb, o), o.color.a * a * a);
    }
    let t = textureSample(tex, samp, o.uv);
    return vec4<f32>(apply_fog(o.color.rgb * t.rgb, o), o.color.a * t.a);
}
