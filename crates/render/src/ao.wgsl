// Oclusión ambiental en espacio de pantalla (estilo Alchemy/GTAO simplificado) a media resolución, con desenfoque
// que respeta bordes de profundidad. Lee la profundidad MSAA (muestra 0) de la pasada principal.
struct U {
    inv_vp: mat4x4<f32>,
    eye: vec4<f32>,
    // x radio (m), y píxeles por unidad de proyección (alto/2 / tan(fov/2)), z fuerza, w sesgo
    p: vec4<f32>,
    // ancho y alto a resolución completa
    size: vec4<f32>,
    vp: mat4x4<f32>,
    // sol (xyz, hacia la luz) y w = sombras de contacto activas
    sun: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@group(0) @binding(2) var src: texture_2d<f32>;

struct O { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex
fn vs(@builtin(vertex_index) i: u32) -> O {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: O;
    o.pos = vec4<f32>(q * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(q.x, 1.0 - q.y);
    return o;
}

fn ld(c: vec2<i32>) -> f32 {
    let m = vec2<i32>(u.size.xy) - vec2<i32>(1);
    return textureLoad(depth, clamp(c, vec2<i32>(0), m), 0);
}
fn wp(c: vec2<i32>, d: f32) -> vec3<f32> {
    let ndc = vec2<f32>((f32(c.x) + 0.5) / u.size.x * 2.0 - 1.0, 1.0 - (f32(c.y) + 0.5) / u.size.y * 2.0);
    let w = u.inv_vp * vec4<f32>(ndc, d, 1.0);
    return w.xyz / w.w;
}
fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// GTAO (Jimenez 2016): por cada rebanada de pantalla se buscan los dos horizontes y se integra el coseno visible analíticamente.
fn gtao(c: vec2<i32>, P: vec3<f32>, N: vec3<f32>, V: vec3<f32>, dist: f32, frag: vec2<f32>) -> f32 {
    let R = u.p.x * 1.3;
    let rpx = clamp(R * u.p.y / dist, 3.0, u.size.y * 0.15);
    let rot = ign(frag) * 3.1415927;
    let jit = fract(ign(frag + vec2<f32>(5.3, 1.7)) * 7.13);
    var vis = 0.0;
    let NS = 4;
    for (var k = 0; k < NS; k++) {
        let a = rot + f32(k) * (3.1415927 / f32(NS));
        let sd = vec2<f32>(cos(a), sin(a));
        // dirección mundo de la rebanada (derivada de un vecino a 3 px) ortogonalizada con V
        let q = c + vec2<i32>(round(sd * 3.0));
        var D = wp(q, ld(q)) - P;
        D = D - V * dot(D, V);
        if (dot(D, D) < 1e-10) { continue; }
        D = normalize(D);
        let axis = normalize(cross(D, V));
        let pn = N - axis * dot(N, axis);
        let pl = length(pn);
        if (pl < 1e-4) { vis += 1.0; continue; }
        let cn = clamp(dot(pn, V) / pl, -1.0, 1.0);
        let n = sign(dot(pn, D)) * acos(cn);
        var c1 = -1.0;
        var c2 = -1.0;
        for (var s = 0; s < 6; s++) {
            let t = (f32(s) + 0.5 + jit) / 6.5;
            let off = sd * (t * t * 0.8 + 0.2 * t) * rpx;
            let p1 = c + vec2<i32>(round(off));
            let p2 = c - vec2<i32>(round(off));
            let d1 = ld(p1);
            let d2 = ld(p2);
            if (d1 < 1.0) {
                let w1 = wp(p1, d1) - P;
                let l1 = length(w1) + 1e-5;
                let f1 = clamp(1.0 - l1 / R, 0.0, 1.0);
                c1 = max(c1, mix(-1.0, dot(w1 / l1, V), f1));
            }
            if (d2 < 1.0) {
                let w2 = wp(p2, d2) - P;
                let l2 = length(w2) + 1e-5;
                let f2 = clamp(1.0 - l2 / R, 0.0, 1.0);
                c2 = max(c2, mix(-1.0, dot(w2 / l2, V), f2));
            }
        }
        var h1 = acos(clamp(c1, -1.0, 1.0));
        var h2 = -acos(clamp(c2, -1.0, 1.0));
        h1 = n + min(h1 - n, 1.5707963);
        h2 = n + max(h2 - n, -1.5707963);
        let a1 = 0.25 * (-cos(2.0 * h1 - n) + cos(n) + 2.0 * h1 * sin(n));
        let a2 = 0.25 * (-cos(2.0 * h2 - n) + cos(n) + 2.0 * h2 * sin(n));
        vis += pl * (a1 + a2);
    }
    let ao = clamp(vis / f32(NS), 0.0, 1.0);
    return pow(ao, 1.4 * u.p.z);
}

// Sombra de contacto: marcha corta hacia el sol; ocluye si la profundidad de pantalla queda por delante del rayo.
fn contact(c: vec2<i32>, P: vec3<f32>, N: vec3<f32>, frag: vec2<f32>) -> f32 {
    let L = normalize(u.sun.xyz);
    if (dot(N, L) <= 0.0) { return 1.0; }
    let jit = ign(frag + vec2<f32>(11.0, 3.0));
    let zS0 = length(P - u.eye.xyz);
    var occ = 0.0;
    for (var i = 0; i < 12; i++) {
        let t = (f32(i) + 0.5 + jit) / 12.0 * 0.9;
        let S = P + N * 0.02 + L * t;
        let cl = u.vp * vec4<f32>(S, 1.0);
        if (cl.w <= 0.0) { break; }
        let ndc = cl.xy / cl.w;
        let px = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * u.size.xy;
        if (px.x < 0.0 || px.y < 0.0 || px.x >= u.size.x || px.y >= u.size.y) { continue; }
        let ci = vec2<i32>(px);
        let d = ld(ci);
        if (d >= 1.0) { continue; }
        let diff = length(S - u.eye.xyz) - length(wp(ci, d) - u.eye.xyz);
        if (diff > 0.03 + 0.05 * t && diff < 0.35) { occ = 1.0; break; }
    }
    _ = zS0;
    return 1.0 - 0.85 * occ;
}

@fragment
fn fs_ao(o: O) -> @location(0) vec4<f32> {
    let c = vec2<i32>(o.pos.xy) * 2 + vec2<i32>(1);
    let d0 = ld(c);
    if (d0 >= 1.0) { return vec4<f32>(1.0, 1.0, 0.0, 1.0); }
    let P = wp(c, d0);
    // normal desde la geometría de profundidad (diferencia más corta en cada eje)
    let dr = ld(c + vec2<i32>(1, 0)); let dl = ld(c - vec2<i32>(1, 0));
    let du = ld(c - vec2<i32>(0, 1)); let dd = ld(c + vec2<i32>(0, 1));
    let hx = select(P - wp(c - vec2<i32>(1, 0), dl), wp(c + vec2<i32>(1, 0), dr) - P, abs(dr - d0) < abs(dl - d0));
    let hy = select(P - wp(c + vec2<i32>(0, 1), dd), wp(c - vec2<i32>(0, 1), du) - P, abs(du - d0) < abs(dd - d0));
    var N = normalize(cross(hx, hy));
    let toeye = u.eye.xyz - P;
    if (dot(N, toeye) < 0.0) { N = -N; }
    let dist = length(toeye);
    let R = u.p.x;
    var cs = 1.0;
    if (u.sun.w > 0.5) { cs = contact(c, P, N, o.pos.xy); }
    if (u.size.z > 0.5) { return vec4<f32>(gtao(c, P, N, toeye / dist, dist, o.pos.xy), cs, 0.0, 1.0); }
    let rpx = clamp(R * u.p.y / dist, 3.0, u.size.y * 0.12);
    let rot = ign(o.pos.xy) * 6.2831853;
    let jit = fract(rot * 7.13);
    var occ = 0.0;
    var cnt = 0.0;
    for (var k = 0; k < 8; k++) {
        let a = rot + f32(k) * 0.7853982;
        let dir = vec2<f32>(cos(a), sin(a));
        for (var s = 0; s < 4; s++) {
            let t = (f32(s) + 0.5 + jit * 0.5) / 4.0;
            let sc = c + vec2<i32>(round(dir * (t * t * 0.75 + 0.25 * t) * rpx));
            let sd = ld(sc);
            cnt += 1.0;
            if (sd >= 1.0) { continue; }
            let V = wp(sc, sd) - P;
            let l = length(V) + 1e-4;
            let cosang = dot(N, V) / l;
            occ += clamp(cosang - u.p.w, 0.0, 1.0) * clamp(1.0 - l / R, 0.0, 1.0);
        }
    }
    let ao = 1.0 - clamp(occ / cnt * 3.2 * u.p.z, 0.0, 0.95);
    return vec4<f32>(ao, cs, 0.0, 1.0);
}

// desenfoque 5x5 sobre la media resolución, con peso por diferencia de profundidad lineal
@fragment
fn fs_blur(o: O) -> @location(0) vec4<f32> {
    let hc = vec2<i32>(o.pos.xy);
    let c = hc * 2 + vec2<i32>(1);
    let d0 = ld(c);
    if (d0 >= 1.0) { return vec4<f32>(1.0, 1.0, 0.0, 1.0); }
    let z0 = length(wp(c, d0) - u.eye.xyz);
    let hm = vec2<i32>(u.size.xy * 0.5) - vec2<i32>(1);
    var sum = vec2<f32>(0.0);
    var wsum = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let h = clamp(hc + vec2<i32>(x, y), vec2<i32>(0), hm);
            let cc = h * 2 + vec2<i32>(1);
            let d = ld(cc);
            let z = length(wp(cc, d) - u.eye.xyz);
            let w = exp(-abs(z - z0) / (0.02 * z0 + 0.03)) * select(0.0, 1.0, d < 1.0);
            sum += textureLoad(src, h, 0).rg * w;
            wsum += w;
        }
    }
    let v = select(vec2<f32>(1.0), sum / wsum, wsum > 1e-4);
    return vec4<f32>(v, 0.0, 1.0);
}
