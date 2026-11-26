"""Estanque del claro (arriba a la derecha de la foto): superficie de agua azul petroleo con contorno medido en la foto, profundidad,
reflejo suave del cielo/acantilado, espuma de orilla y salpicaduras bajo el desague; mas una cinta de orilla de arena/tierra
rosada irregular (con labio de roca en la orilla norte/oeste) que sigue la altura real del terreno.
Origen del objeto = (0,0,0) del mapa (coordenadas de mundo); en el .dmap: entity estanque, pos 0 0 0, prop collide none.

  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude/uploads \\
     org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/obj_estanque.py -- [out=...glb] [terrain=...glb] [ppm=96] [gain=r,g,b]
El contorno sale de la mascara de agua de la foto (rectificada al plano del agua) suavizada y con ruido fino; el agua es un material
Principled normal (sin tocar el shader del motor) con alfa recortado (MASK) y normal map de rizado muy suave.
"""
import math
import os
import sys

import bmesh
import bpy
import numpy as np

sys.path.insert(0, "/home/deck/DSTS-engine/tools/blender")
import obj_acan_lib as C  # noqa: E402
import photo_ref as PR  # noqa: E402

A = C.args()
OUT = A.get("out", "/home/deck/DSTS-textures/maps/obj/estanque.glb")
TERRAIN = A.get("terrain", "/home/deck/DSTS-textures/maps/claro_terreno.glb")
REF = A.get("ref", "/home/deck/.claude/uploads/05277c64-bdc4-43b0-91e1-95442a9ed3e9/768fc779-image.webp")
PPM = int(A.get("ppm", 96))
WGAIN = np.array([float(v) for v in A.get("gain", "0.13,0.82,1.0").split(",")], np.float32)    # albedo del agua (el motor la ilumina)
SGAIN = np.array([float(v) for v in A.get("sgain", "1.0,1.0,1.0").split(",")], np.float32)       # arena de orilla
WATER_Y = -0.45                # superficie del agua (= make_map.WATER_PLANE): 45 cm bajo el suelo, deja ver el labio de roca de la orilla
# Coordenadas medidas con la camara v1 (desague 6.9,-32.45; ventana del labio x 0.3..9.9, z -31.8..-22.0) migradas a la camara actual
CX, CZ = PR.remap_old(6.9, -32.45)
_la, _lb = PR.remap_old(0.3, -31.8), PR.remap_old(9.9, -22.0)
LIP_X0, LIP_X1 = min(_la[0], _lb[0]), max(_la[0], _lb[0])
LIP_Z0, LIP_Z1 = min(_la[1], _lb[1]), max(_la[1], _lb[1])
X0, X1, Z0, Z1 = -1.5, 14.0, -33.0, -17.5
NX, NZ = int((X1 - X0) * PPM), int((Z1 - Z0) * PPM)
TN = PR.TARGET_N                                      # objetivo de la captura Norte
col = C.new_collection("estanque_export")


def water_mask():
    """Mascara (NZ, NX) 0..1 del agua: foto N rectificada al plano del agua, suavizada y con borde irregular."""
    ref = PR.load_ref(REF)
    im = ref[:PR.HN]
    c = PR.classes(im)
    w = PR.box_blur(c["water"], 3)
    xs = X0 + (np.arange(NX) + 0.5) / PPM
    zs = Z0 + (np.arange(NZ) + 0.5) / PPM
    m = np.zeros((NZ, NX), np.float32)
    for r0 in range(0, NZ, 256):
        Xg, Zg = np.meshgrid(xs, zs[r0:r0 + 256])
        P = np.stack([Xg, np.full_like(Xg, WATER_Y), Zg], -1)
        px, _ = PR.project(P, TN)
        u = np.clip(px[..., 0], 0, PR.W - 1.001)          # mas alla del borde derecho: se prolonga la ultima columna
        v = px[..., 1]
        ok = (v >= 0) & (v < PR.HN - 1)
        val = PR.bilinear(w[..., None], u, np.clip(v, 0, PR.HN - 1.001))[..., 0]
        m[r0:r0 + 256] = np.where(ok, val, 0.0)
    return m


def build():
    T = C.Terrain(TERRAIN)
    m = water_mask()
    xs = X0 + (np.arange(NX) + 0.5) / PPM
    zs = Z0 + (np.arange(NZ) + 0.5) / PPM
    Xg, Zg = np.meshgrid(xs, zs)
    th = np.asarray(T(Xg, Zg)).astype(np.float32)
    # el estanque hundido del terreno tambien cuenta como agua (rellena huecos de la mascara)
    m = np.maximum(m, (th < WATER_Y + 0.05).astype(np.float32))
    # canal bajo el desague (la foto lo pinta como agua oscura hasta el muro)
    cx, cz = CX, CZ
    chan = (np.abs(Xg - cx) < 0.55 + 0.25 * np.clip((Zg - cz), 0, 1.2)) & (Zg < cz + 2.5) & (Zg > cz + 1.4)
    m = np.maximum(m, chan.astype(np.float32))
    # suavizado + ruido fino -> contorno natural
    ms = C.blur2(m, int(0.10 * PPM))
    nz_ = C.fbm(NZ, NX, (Z1 - Z0) / 0.5, (X1 - X0) / 0.5, 71, 4) - 0.5
    ms = ms + nz_ * 0.30
    mask = ms > 0.5
    depth = C.blur2(mask.astype(np.float32), int(0.55 * PPM))              # 0 orilla .. ~1 centro (profundidad aparente)
    din = C.blur(mask.astype(np.float32), int(0.04 * PPM))                 # para la espuma
    edge = np.clip((0.5 - np.abs(ms - 0.5)) * 0, 0, 1)

    # ---------------- textura del agua
    k = (Z1 - Z0) / NZ
    rip = C.fbm(NZ, NX, (Z1 - Z0) / 0.45, (X1 - X0) / 2.2, 72, 4)             # rizado alargado en x
    rip2 = C.fbm(NZ, NX, (Z1 - Z0) / 0.12, (X1 - X0) / 0.35, 73, 3)
    hm = ((rip - 0.5) * 0.010 + (rip2 - 0.5) * 0.004).astype(np.float32)
    nrm = C.normal_from_height(hm, PPM, 0.9)
    base = np.array([40.0, 75.0, 84.0], np.float32) / 255.0                     # medido en la foto: (40,75,84), casi uniforme
    shade = 1.0 - 0.16 * np.exp(-depth * 4.0)                                 # algo mas oscuro junto a la orilla (reflejo de la roca)
    zt = np.clip((Zg - Z0) / (Z1 - Z0), 0, 1)                                 # 0 = lejos (norte) ... 1 = cerca
    fres = (0.07 * (1 - zt) ** 1.5)[..., None]                                # fresnel falso: mas cielo en lo lejano/rasante
    sky = np.array([0.45, 0.62, 0.70], np.float32)
    streak = (C.fbm(NZ, NX, (Z1 - Z0) / 0.9, (X1 - X0) / 3.0, 74, 3) - 0.5)
    c = base[None, None] * WGAIN[None, None]
    c = np.broadcast_to(c, (NZ, NX, 3)).copy()
    c = c * (shade[..., None] * (1.0 + 0.18 * streak[..., None]))
    c = c * (1 - fres) + sky * fres * 0.35
    # espuma de orilla (fina, rota) y salpicadura bajo el desague
    foam = (1 - C.sstep(din / 0.55)) * mask * C.sstep((C.fbm(NZ, NX, (Z1 - Z0) / 0.07, (X1 - X0) / 0.07, 75, 3) - 0.38) / 0.2)
    sp_r = np.hypot((Xg - cx) / 0.55, (Zg - (cz + 2.15)) / 0.35)
    rings = np.exp(-((np.mod(sp_r, 0.5) - 0.25) / 0.06) ** 2) * (1 - C.sstep(sp_r / 3.0)) * mask
    foam = np.clip(foam * 0.10 + rings * 0.16 + (1 - C.sstep(sp_r / 0.35)) * 0.18 * mask, 0, 1)[..., None]
    c = c * (1 - foam) + np.array([0.72, 0.86, 0.86], np.float32) * foam
    alpha = np.clip((ms - 0.5) * 24 + 0.5, 0, 1)
    rgba = np.concatenate([np.clip(c, 0, 1), alpha[..., None]], -1).astype(np.float32)
    rough = np.clip(0.80 - 0.10 * (rip - 0.5) + 0.1 * foam[..., 0], 0.5, 1.0).astype(np.float32)
    agua = C.make_mat("agua_estanque", base=C.new_img("agua_estanque_c", rgba),
                      orm=C.new_img("agua_estanque_orm", np.stack([np.ones_like(rough), rough, np.zeros_like(rough)], -1), False),
                      nrm=C.new_img("agua_estanque_n", nrm, False), alpha=True)
    agua.node_tree.nodes["Principled BSDF"].inputs["Specular IOR Level"].default_value = 0.08

    # ---------------- malla del agua: la superficie se apoya en el terreno donde este por encima del nivel (orilla humeda)
    step = 0.08
    gx = np.arange(X0, X1 + 1e-6, step)
    gz = np.arange(Z0, Z1 + 1e-6, step)
    GX, GZ = np.meshgrid(gx, gz)
    ty = np.asarray(T(GX, GZ))
    Y = np.full_like(ty, WATER_Y, dtype=np.float32)                            # superficie plana (el terreno la tapa donde esta por encima)
    P = np.stack([GX, Y, GZ], -1)
    uv = np.stack([(GX - X0) / (X1 - X0), (GZ - Z0) / (Z1 - Z0)], -1)
    f = C.grid_faces(len(gx), len(gz))
    # celdas: solo las que tocan agua
    si = np.clip(((GX - X0) * PPM).astype(int), 0, NX - 1)
    sj = np.clip(((GZ - Z0) * PPM).astype(int), 0, NZ - 1)
    wv = mask[sj, si].ravel()
    wv = C.blur(wv.reshape(GX.shape).astype(np.float32), 2).ravel() > 0.01
    f = f[wv[f].any(1)]
    verts = P.reshape(-1, 3)
    me = C.make_mesh("estanque_agua", verts, f, None, uv.reshape(-1, 2), [agua])
    o = bpy.data.objects.new("estanque_agua", me)
    col.objects.link(o)
    ensure_up(me)
    return T, mask, ms, depth, th


def ensure_up(me):
    nb = np.array(C.B((0, 1, 0)))
    if sum(np.dot(np.array(p.normal), nb) for p in me.polygons[:300]) < 0:
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.reverse_faces(bm, faces=bm.faces)
        bm.to_mesh(me)
        bm.free()
    me.update()


def sand_material():
    n = 1024
    h = w = n
    sp = C.vnoise(h, w, n // 3, n // 3, 81, wrap=True)
    sp2 = C.vnoise(h, w, n // 9, n // 9, 82, wrap=True)
    big = C.fbm(h, w, 4, 4, 83, 4)
    pb = (C.vnoise(h, w, 56, 56, 84, wrap=True) > 0.82).astype(np.float32)
    base = np.array([0.67, 0.55, 0.45], np.float32)                           # foto: tierra rosada ~ (163,134,107)
    c = base * (0.80 + 0.35 * big[..., None]) * (0.86 + 0.28 * sp[..., None]) * (0.92 + 0.16 * sp2[..., None])
    c = np.where(pb[..., None] > 0, c * 0.78, c) * SGAIN
    hm = (sp2 - 0.5) * 0.04 + (sp - 0.5) * 0.015 + pb * 0.01
    return C.pbr_mat("orilla_arena", np.clip(c, 0, 1).astype(np.float32), np.full((h, w), 0.95, np.float32), np.zeros((h, w), np.float32),
                     C.normal_from_height(hm.astype(np.float32), n / 3.0, 1.0))


def lip_material():
    n = 1024
    h = w = n
    v1 = C.fbm(h, w, 24, 24, 91, 5)
    v0 = C.fbm(h, w, 8, 8, 92, 3)
    t = C.sstep((0.6 * v1 + 0.4 * v0 - 0.36) / 0.26)
    ramp = np.array([[0.30, 0.21, 0.16], [0.47, 0.35, 0.28], [0.64, 0.50, 0.40], [0.78, 0.62, 0.50]], np.float32)
    xp = np.array([0.0, 0.3, 0.65, 1.0], np.float32)
    c = np.stack([np.interp(t, xp, ramp[:, k]) for k in range(3)], -1).astype(np.float32)
    gm = (C.sstep((C.fbm(h, w, 5, 5, 93, 3) - 0.45) / 0.1) * 0.5)[..., None]
    c = c * (1 - gm) + np.array([0.5, 0.5, 0.44], np.float32) * (0.55 + 0.9 * t[..., None]) * gm
    c = c * (0.8 + 0.4 * C.vnoise(h, w, 128, 128, 94, wrap=True)[..., None]) * np.array([1.05, 0.85, 0.62], np.float32)
    hm = (v1 - 0.5) * 0.06 + (v0 - 0.5) * 0.09
    return C.pbr_mat("orilla_roca", np.clip(c, 0, 1).astype(np.float32), np.full((h, w), 0.9, np.float32), np.zeros((h, w), np.float32),
                     C.normal_from_height(hm.astype(np.float32), n / 2.0, 1.6))


def lip(T):
    """Labio de roca del borde de la meseta (orilla norte/oeste, la que mira a la camara): marching squares sobre la curva de nivel
    y = -0.06 del terreno; cada segmento se convierte en una tira casi vertical de roca que baja hacia el agua."""
    rock = lip_material()
    step = 0.06
    gx = np.arange(X0, X1 + 1e-6, step)
    gz = np.arange(Z0, Z1 + 1e-6, step)
    GX, GZ = np.meshgrid(gx, gz)
    F = C.blur(np.asarray(T(GX, GZ)).astype(np.float32), 2) + 0.06
    gy, gxx = np.gradient(F, step)
    a, b = F[:-1, :-1], F[:-1, 1:]
    d, c = F[1:, :-1], F[1:, 1:]
    X, Z = GX[:-1, :-1], GZ[:-1, :-1]

    def edge(f0, f1, p0, p1):
        t = np.where(f0 != f1, f0 / np.where(f0 != f1, f0 - f1, 1), 0.5)
        return p0 + (p1 - p0) * t[..., None], (f0 > 0) != (f1 > 0)
    # esquinas: a(i,j) b(i+1,j) c(i+1,j+1) d(i,j+1)
    pa = np.stack([X, Z], -1)
    pb = pa + np.array([step, 0])
    pc = pa + np.array([step, step])
    pd = pa + np.array([0, step])
    e0, m0 = edge(a, b, pa, pb)
    e1, m1 = edge(b, c, pb, pc)
    e2, m2 = edge(d, c, pd, pc)
    e3, m3 = edge(a, d, pa, pd)
    n_cross = m0.astype(int) + m1 + m2 + m3
    segs0, segs1 = [], []
    for (ma, ea, mb, eb) in ((m0, e0, m1, e1), (m0, e0, m2, e2), (m0, e0, m3, e3), (m1, e1, m2, e2), (m1, e1, m3, e3), (m2, e2, m3, e3)):
        sel = (n_cross == 2) & ma & mb
        segs0.append(ea[sel])
        segs1.append(eb[sel])
    sel4 = n_cross == 4
    segs0 += [e0[sel4], e1[sel4]]
    segs1 += [e3[sel4], e2[sel4]]
    P0 = np.concatenate(segs0)
    P1 = np.concatenate(segs1)
    mid = (P0 + P1) / 2
    ii = np.clip(((mid[:, 0] - X0) / step).astype(int), 0, len(gx) - 1)
    jj = np.clip(((mid[:, 1] - Z0) / step).astype(int), 0, len(gz) - 1)
    g = np.stack([gxx[jj, ii], gy[jj, ii]], -1)
    n = -g / (np.linalg.norm(g, axis=-1, keepdims=True) + 1e-9)                  # hacia el agua (F decrece)
    keep = (n[:, 1] > 0.12) & (mid[:, 0] > LIP_X0 - 1.0) & (mid[:, 0] < LIP_X1 + 4.0) & (mid[:, 1] > LIP_Z0 - 1.5) & (mid[:, 1] < LIP_Z1 + 1.5)
    P0, P1, n = P0[keep], P1[keep], n[keep]
    print("[estanque] segmentos de labio:", len(P0))

    def disp(x, z, y):
        return (C.vnoise(1, 1, 1, 1, 0)[0, 0] * 0) + 0.0
    # ruido determinista por posicion (tabla hash simple)
    def hnoise(x, z, y, sc, seed):
        v = np.sin(x * 12.9898 / sc + z * 78.233 / sc + y * 37.719 / sc + seed) * 43758.5453
        return v - np.floor(v)
    rows = 4
    V, UV, Fc = [], [], []
    base_i = 0
    for r in range(rows):
        pass
    depth = lambda p: 0.30 + 0.28 * hnoise(np.round(p[:, 0] * 8), np.round(p[:, 1] * 8), 0.0, 1.0, 3.0)   # noqa: E731
    ends = []
    for P in (P0, P1):
        top = 0.06 + 0.05 * hnoise(np.round(P[:, 0] * 20), np.round(P[:, 1] * 20), 0.0, 3.0, 5.0)
        dep = 0.55 + 0.35 * hnoise(np.round(P[:, 0] * 10), np.round(P[:, 1] * 10), 0.0, 5.0, 3.0)
        ends.append((P, top, dep))
    verts = []
    for (P, top, dep) in ends:
        for r in range(rows):
            t = r / (rows - 1)
            y = top - dep * t
            out = (0.10 * (1 - t) + 0.02) * (hnoise(np.round(P[:, 0] * 14), np.round(P[:, 1] * 14), y * 6, 2.0, 11.0) - 0.3)   # irregular
            xz = P + n * (out + 0.03)[:, None]
            verts.append(np.stack([xz[:, 0], y, xz[:, 1]], -1))
    # verts: lista de 2*rows arreglos (N,3): [P0 r0..r3, P1 r0..r3]
    N = len(P0)
    Vv = np.concatenate(verts, 0)
    idx = lambda e, r: (e * rows + r) * N + np.arange(N)       # noqa: E731
    tris = []
    for r in range(rows - 1):
        a0, a1, b0, b1 = idx(0, r), idx(0, r + 1), idx(1, r), idx(1, r + 1)
        tris.append(np.stack([a0, b0, b1], 1))
        tris.append(np.stack([a0, b1, a1], 1))
    Fc = np.concatenate(tris)
    # orientacion: normal geometrica hacia el agua
    e1_ = Vv[Fc[:, 1]] - Vv[Fc[:, 0]]
    e2_ = Vv[Fc[:, 2]] - Vv[Fc[:, 0]]
    gn = np.cross(e1_, e2_)
    nn_ = np.concatenate([n] * (rows - 1) * 2)
    flip = (gn[:, 0] * nn_[:, 0] + gn[:, 2] * nn_[:, 1]) < 0
    Fc[flip] = Fc[flip][:, ::-1]
    uv = np.stack([(Vv[:, 0] * 0.8 + Vv[:, 2] * 0.6) / 1.5, Vv[:, 1] / 1.5 + 0.5], -1)
    me = C.make_mesh("orilla_roca", Vv, Fc, None, uv, [rock])
    col.objects.link(bpy.data.objects.new("orilla_roca", me))


def main():
    T, mask, ms, depth, th = build()
    lip(T)
    C.export(col, OUT, mask=("agua_estanque",))


main()
