"""Acantilado de roca del claro (arriba a la derecha de la foto): pared estratificada con displacement + salida de roca con la
puerta metalica gris, desagüe/tuberia con goteo y borde de tierra al pie. Modelo en coordenadas de MUNDO restando el origen
(centro de la base: X0,Z0); en el .dmap la entidad `acantilado` va en pos X0 0 Z0.

  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude/jobs/05277c64/tmp \\
     org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/obj_acantilado.py -- [out=...glb] [terrain=...glb] [ppm=256] [gain=1.0]
Texturas procedurales (numpy) 4096x2048 albedo + normal, ORM; relieve compartido por geometria (paso bajo) y normal map (detalle).
"""
import math
import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Matrix

sys.path.insert(0, "/home/deck/DSTS-engine/tools/blender")
import obj_acan_lib as C  # noqa: E402

A = C.args()
OUT = A.get("out", "/home/deck/DSTS-textures/maps/obj/acantilado.glb")
TERRAIN = A.get("terrain", "/home/deck/DSTS-textures/maps/claro_terreno.glb")
PPM = int(A.get("ppm", 256))
GAIN = np.array([float(v) for v in A.get("gain", "1.2,1.0,0.62").split(",")], np.float32)
X0, Z0 = 4.5, -32.5            # origen del objeto (mundo)
WALL_Z = -32.45                # plano de la pared principal
OUT_Z = -31.2                 # plano frontal de la salida de roca (donde esta la puerta)
OUT_X_SIDE = abs(-31.2 + 32.45)     # anchura (m) del lateral = OUT_Z - WALL_Z
OUT_X = 8.5                    # donde empieza la salida
XA, XB = -2.0, 13.9
YA, YB = -0.8, 7.2
TW, TH = 16.0, YB - YA         # metros que cubre la textura (u: x desde XA; v: y desde YA)
NW, NH = int(TW * PPM), int(TH * PPM)

# --- migracion de la camara v1 (pitch 35/fov 35, la que se uso para medir X0/Z0/WALL_Z/OUT_*) a la actual (photo_ref.CAM): lo lejano de la foto
# cubre menos metros con la camara nueva (menos perspectiva), asi que el objeto se coloca ESCALADO en el .dmap (entity scale SX SY SZ) para que
# caiga en los mismos pixeles. SX sale de proyectar los extremos de la pared; SY (vertical) y SZ (profundidad) de resolver las mismas
# alturas/profundidades en pixeles (ratios 0,86-0,89 y ~0,78 en el centro de la pared).
import photo_ref as PR  # noqa: E402
_A, _B, _D = PR.remap_old(XA, WALL_Z), PR.remap_old(XB, WALL_Z), PR.remap_old(6.9, WALL_Z)
SX, SY, SZ = (_B[0] - _A[0]) / (XB - XA), 0.87, 0.78
POS = (_D[0] - SX * (6.9 - X0), 0.0, _D[1] - SZ * (WALL_Z - Z0))

col = C.new_collection("acantilado_export")


def L(p):
    """mundo -> local del objeto"""
    return (p[0] - X0, p[1], p[2] - Z0)


# ---------------------------------------------------------------------------------------------------------------
# Relieve y texturas de la roca
# ---------------------------------------------------------------------------------------------------------------
def rock_maps():
    h, w = NH, NW
    Y = (np.arange(h, dtype=np.float32) + 0.5)[:, None] / PPM
    # --- relieve (m). Geometria = solo las capas anchas; el detalle va al normal map
    big = (C.fbm(h, w, TH / 3.0, TW / 3.5, 11, 3) - 0.5) * 0.45
    s = Y + (C.fbm(h, w, TH / 5.0, TW / 2.2, 12, 3) - 0.5) * 1.6
    fr = (s / 0.8) % 1.0
    ledge = (fr ** 1.7) * 0.07
    st = C.fbm(h, w, TH / 1.3, TW / 0.30, 13, 4)                     # vetas inclinadas (ruido alargado y cizallado)
    shift = (np.arange(h) * 0.55).astype(np.int64)
    st = np.take_along_axis(st, (np.arange(w)[None, :] + shift[:, None]) % w, 1)
    rid = (1 - np.abs(2 * st - 1)) ** 2 * 0.06
    f1, f2 = C.voronoi(h, w, int(TH / 0.6), int(TW / 0.6), 14)
    dome = (1 - np.clip(f1, 0, 1)) * 0.05
    wn = C.fbm(h, w, TH / 0.55, TW / 0.35, 18, 5)                       # grietas irregulares: curvas de nivel del ruido
    wn = np.take_along_axis(wn, (np.arange(w)[None, :] + (np.arange(h) * 0.3).astype(np.int64)[:, None]) % w, 1)
    crack = C.sstep(((1 - np.abs(2 * wn - 1)) - 0.90) / 0.07)
    g1, g2, gid = C.voronoi(h, w, int(TH / 0.09), int(TW / 0.09), 17, ids=True)      # granos/bloques de ~9 cm
    gcr = 1 - C.sstep((g2 - g1) / 0.18)
    fine = (C.fbm(h, w, TH / 0.16, TW / 0.16, 15, 3) - 0.5) * 0.07 + (C.fbm(h, w, TH / 0.35, TW / 0.35, 32, 3) - 0.5) * 0.09
    hdet = dome * 0.5 - crack * 0.05 + fine + (1 - np.clip(g1, 0, 1)) * 0.02 * (0.5 + gid) - gcr * 0.012
    hm = big + ledge + rid + dome * 0.5 + hdet
    hm = hm.astype(np.float32)
    # --- color (medido en la foto: medio ~ (125,100,75), grietas ~ (45,30,25), claros ~ (190,150,110), parches gris verdoso)
    v1 = C.fbm(h, w, TH / 0.12, TW / 0.12, 21, 5)                         # motas de 5-15 cm
    v2 = C.fbm(h, w, TH / 1.0, TW / 1.0, 22, 4)
    n2 = C.fbm(h, w, TH / 1.3, TW / 1.3, 27, 3)
    v0 = C.fbm(h, w, TH / 0.30, TW / 0.30, 31, 3)
    t = C.sstep((0.45 * v1 + 0.30 * v0 + 0.25 * v2 - 0.36) / 0.26)
    ramp = np.array([[0.30, 0.21, 0.16], [0.47, 0.35, 0.28], [0.64, 0.50, 0.40], [0.78, 0.62, 0.50]], np.float32)
    xp = np.array([0.0, 0.3, 0.65, 1.0], np.float32)
    c = np.stack([np.interp(t, xp, ramp[:, k]) for k in range(3)], -1).astype(np.float32)
    ora = C.sstep((C.fbm(h, w, TH / 0.7, TW / 0.7, 28, 3) - 0.55) / 0.15)[..., None] * 0.55
    c = c * (1 - ora) + c * np.array([1.05, 0.88, 0.80], np.float32) * ora
    spk = C.vnoise(h, w, int(TH / 0.02), int(TW / 0.02), 24)
    gm = (C.sstep((n2 - 0.45) / 0.10) * (0.45 + 0.55 * C.sstep((v1 - 0.35) / 0.3)))[..., None]       # parches gris verdoso
    gr = np.array([0.50, 0.50, 0.44], np.float32) * (0.55 + 0.9 * t[..., None])
    c = c * (1 - gm) + gr * gm
    c = c * (0.80 + 0.40 * spk[..., None])
    pits = (C.sstep((C.fbm(h, w, TH / 0.07, TW / 0.07, 29, 4) - 0.66) / 0.06) * 0.8)[..., None]
    low = C.blur2(hdet, 10)
    ao = np.clip((low - hdet) * 12.0, 0, 1)
    dk = np.clip(ao * 0.8 + crack * 0.75 + gcr * 0.12, 0, 1)[..., None]
    c = c * (1 - dk * 0.55) + ramp[0] * 0.8 * dk * 0.55
    c = c * (1 - pits * 0.6) + ramp[0] * 0.8 * pits * 0.6
    c = c * (1 + np.clip((hdet - low) * 8.0, 0, 0.3))[..., None]
    lum = c.mean(-1)
    lm = C.blur2(lum[::8, ::8], 20)                       # tono medio a escala de ~0,6 m: uniforma (la foto es homogenea)
    lm = np.kron(lm, np.ones((8, 8), np.float32))[:h, :w]
    c = c * ((0.43 / np.maximum(lm, 0.05)) ** 0.75)[..., None]
    c = np.clip(c * GAIN, 0, 1).astype(np.float32)
    nrm = C.normal_from_height(hm, PPM, 1.8)
    if os.environ.get("TEX_DUMP"):
        for nm, a in (("alb", c), ("nrm", nrm)):
            cr = (np.clip(a[:768, 2560:3584], 0, 1) * 255).astype(np.uint8)[::-1]
            with open(os.path.join(os.environ["TEX_DUMP"], nm + ".ppm"), "wb") as f:
                f.write(b"P6 %d %d 255\n" % (cr.shape[1], cr.shape[0]) + cr.tobytes())
    rough = np.clip(0.9 - 0.1 * spk + 0.05 * dk[..., 0], 0.6, 1.0).astype(np.float32)
    return hm, c, nrm, rough, ao


def rock_material():
    hm, c, nrm, rough, ao = rock_maps()
    # ORM reducido: la rugosidad/AO varian poco (1024x512 basta)
    k = 4
    orm_r = rough.reshape(NH // k, k, NW // k, k).mean((1, 3))
    orm_a = (1 - 0.6 * np.clip(ao, 0, 1)).reshape(NH // k, k, NW // k, k).mean((1, 3)).astype(np.float32)
    mat = C.make_mat("acantilado_roca", base=C.new_img("acantilado_roca_c", c),
                     orm=C.new_img("acantilado_roca_orm", np.stack([orm_a, orm_r, np.zeros_like(orm_r)], -1), False),
                     nrm=C.new_img("acantilado_roca_n", nrm, False))
    ww = int(OUT_X_SIDE * PPM)
    side = C.make_mat("acantilado_roca_lado", base=C.new_img("acantilado_roca_lado_c", np.clip(c[:, :ww] * np.array([1.8, 1.7, 1.55], np.float32), 0, 1)),
                      orm=C.new_img("acantilado_roca_lado_orm", np.stack([np.ones((64, 64), np.float32), np.full((64, 64), 0.9, np.float32), np.zeros((64, 64), np.float32)], -1), False),
                      nrm=C.new_img("acantilado_roca_lado_n", nrm[:, :ww], False))
    return mat, hm, side


# ---------------------------------------------------------------------------------------------------------------
# Superficies desplazadas (pared, salida, lateral)
# ---------------------------------------------------------------------------------------------------------------
def displaced_face(name, mat, hgeo, org, U, V, Nn, u_len, v_len, u_tex0, fade_edges, step=0.07, amp=1.0, uw=None, carve=None):
    """Rejilla sobre el plano org + u*U + v*V (U,V,N vectores unitarios motor, U x V = N), desplazada por hgeo(u,v)*N.
    u_tex0 = metros de textura donde empieza la cara (UV u = (u_tex0 + u)/TW; v = (y - YA)/TH)."""
    nu, nv = int(round(u_len / step)) + 1, int(round(v_len / step)) + 1
    us = np.linspace(0, u_len, nu)
    vs = np.linspace(0, v_len, nv)
    Uu, Vv = np.meshgrid(us, vs, indexing="xy")
    tu = np.clip(((u_tex0 + Uu) * PPM).astype(int), 0, NW - 1)
    tv = np.clip((Vv * PPM).astype(int), 0, NH - 1)
    d = hgeo[tv, tu] * amp
    fade = np.ones_like(d)
    e = 0.30
    if fade_edges[0]:
        fade = np.minimum(fade, C.sstep(Uu / e))
    if fade_edges[1]:
        fade = np.minimum(fade, C.sstep((u_len - Uu) / e))
    if fade_edges[2]:
        fade = np.minimum(fade, C.sstep(Vv / 0.8))     # el pie se funde con el suelo
    d = d * fade
    if carve is not None:                       # zona plana (puerta): (x_centro, semiancho, y_max) en mundo
        cxw, hw, ym = carve
        wx = org[0] + Uu
        wy = org[1] + Vv
        m = C.sstep((np.abs(wx - cxw) - hw) / 0.5) + C.sstep((wy - ym) / 0.8)
        d = d * np.clip(m, 0, 1)
    org = np.asarray(org, float)
    P = org[None, None] + Uu[..., None] * np.asarray(U)[None, None] + Vv[..., None] * np.asarray(V)[None, None] + d[..., None] * np.asarray(Nn)[None, None]
    uv = np.stack([(u_tex0 + Uu) / (uw or TW), Vv / TH], -1)
    verts = np.array([L(p) for p in P.reshape(-1, 3)])
    f = C.grid_faces(nu, nv)
    me = C.make_mesh(name, verts, f, None, uv.reshape(-1, 2), [mat])
    # orientacion: normal geometrica debe apuntar a N (Blender)
    o = bpy.data.objects.new(name, me)
    col.objects.link(o)
    me.calc_loop_triangles()
    nb = C.B(Nn)
    s = sum(np.dot(np.array(p.normal), np.array(nb)) for p in me.polygons[: min(200, len(me.polygons))])
    if s < 0:
        me.polygons.foreach_set("use_smooth", [True] * len(me.polygons))
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.reverse_faces(bm, faces=bm.faces)
        bm.to_mesh(me)
        bm.free()
    me.update()
    return o


# ---------------------------------------------------------------------------------------------------------------
# Piezas modeladas con bmesh (puerta, desagüe, tuberia)
# ---------------------------------------------------------------------------------------------------------------
def bm_box(bm, c, s, bevel=0.0):
    c = L(c)
    M = Matrix.Translation(C.B(c)) @ Matrix.Diagonal((s[0], s[2], s[1], 1.0))
    r = bmesh.ops.create_cube(bm, size=1.0, matrix=M)
    if bevel > 0:
        edges = {e for v in r["verts"] for e in v.link_edges}
        bmesh.ops.bevel(bm, geom=list(edges), offset=bevel, segments=2, affect="EDGES")
    return r["verts"]


def bm_cyl(bm, c, r, depth, axis="z", segs=20, sx=1.0):
    """Cilindro de radio r y longitud depth con eje paralelo a x|y|z (motor); sx escala el diametro en x (arcos achatados)."""
    c = L(c)
    ax = {"z": Matrix.Rotation(math.radians(90), 4, "X"), "x": Matrix.Rotation(math.radians(90), 4, "Y"), "y": Matrix.Identity(4)}[axis]
    M = Matrix.Translation(C.B(c)) @ ax
    bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=False, segments=segs, radius1=r, radius2=r, depth=depth, matrix=M)


def metal_material():
    n = 1024
    h = w = n
    sp = C.vnoise(h, w, n // 2, n // 2, 31, wrap=True)
    streak = C.vnoise(h, w, 6, n // 3, 32, wrap=True)
    scr = (C.vnoise(h, w, 40, 400, 33, wrap=True) > 0.93).astype(np.float32)
    stain = C.fbm(h, w, 5, 5, 34, 4)
    base = np.array([0.52, 0.60, 0.58], np.float32)       # chapa pintada gris verdoso oscuro (foto ~ (39,42,38) en sombra)
    c = base * (0.85 + 0.2 * streak[..., None]) * (0.92 + 0.16 * sp[..., None])
    c = c * (0.75 + 0.4 * stain[..., None])
    c = np.clip(c + scr[..., None] * 0.08, 0, 1)
    hm = (streak - 0.5) * 0.0015 + (sp - 0.5) * 0.0008 + scr * 0.0004
    rough = np.clip(0.42 + 0.3 * stain + scr * 0.2, 0, 1).astype(np.float32)
    metal = np.full((h, w), 0.22, np.float32)
    return C.pbr_mat("acantilado_metal", c.astype(np.float32), rough, metal, C.normal_from_height(hm.astype(np.float32), n, 1.0))


def concrete_material():
    n = 1024
    h = w = n
    sp = C.vnoise(h, w, n // 2, n // 2, 41, wrap=True)
    st = C.fbm(h, w, 4, 4, 42, 4)
    mo = C.fbm(h, w, 12, 12, 43, 3)
    base = np.array([0.50, 0.55, 0.50], np.float32)
    c = base * (0.8 + 0.3 * st[..., None]) * (0.9 + 0.2 * sp[..., None])
    green = C.sstep((mo - 0.55) / 0.2)[..., None] * 0.5
    c = c * (1 - green) + np.array([0.30, 0.42, 0.26], np.float32) * green
    hm = (sp - 0.5) * 0.004 + (st - 0.5) * 0.01
    return C.pbr_mat("acantilado_hormigon", np.clip(c * np.array([0.80, 0.88, 0.85], np.float32), 0, 1).astype(np.float32), np.full((h, w), 0.9, np.float32), np.zeros((h, w), np.float32),
                     C.normal_from_height(hm.astype(np.float32), n / 1.0, 1.0))


def dirt_material():
    n = 1024
    h = w = n
    sp = C.vnoise(h, w, n // 3, n // 3, 51, wrap=True)
    sp2 = C.vnoise(h, w, n // 8, n // 8, 52, wrap=True)
    big = C.fbm(h, w, 4, 4, 53, 4)
    peb = (C.vnoise(h, w, 48, 48, 54, wrap=True) > 0.8).astype(np.float32)
    base = np.array([0.66, 0.54, 0.43], np.float32)
    c = base * (0.82 + 0.3 * big[..., None]) * (0.85 + 0.3 * sp[..., None]) * (0.92 + 0.16 * sp2[..., None])
    c = np.where(peb[..., None] > 0, c * 0.78, c)
    hm = (sp2 - 0.5) * 0.04 + (sp - 0.5) * 0.015 + peb * 0.01
    return C.pbr_mat("acantilado_tierra", np.clip(c, 0, 1).astype(np.float32), np.full((h, w), 0.95, np.float32),
                     np.zeros((h, w), np.float32), C.normal_from_height(hm.astype(np.float32), n / 2.0, 1.0))


def water_mat():
    m = C.make_mat("acantilado_goteo", color=(0.60, 0.85, 0.92, 0.55), rough=0.1, blend=True)
    m.node_tree.nodes["Principled BSDF"].inputs["Alpha"].default_value = 0.55
    return m


# ---------------------------------------------------------------------------------------------------------------
def main():
    rock, hm, rock_side = rock_material()
    # relieve geometrico = paso bajo (celdas de ~7 cm)
    k = 18
    hgeo = np.kron(hm[: NH // k * k, : NW // k * k].reshape(NH // k, k, NW // k, k).mean((1, 3)), np.ones((k, k), np.float32))
    hgeo = C.blur(hgeo, 6)
    full = np.zeros((NH, NW), np.float32)
    full[: hgeo.shape[0], : hgeo.shape[1]] = hgeo
    hgeo = full

    # pared principal (hacia +z), salida frontal (hacia +z) y lateral oeste de la salida (hacia -x)
    displaced_face("pared", rock, hgeo, (XA, YA, WALL_Z), (1, 0, 0), (0, 1, 0), (0, 0, 1), OUT_X - XA, TH, 0.0, (False, True, True))
    displaced_face("salida_frente", rock, hgeo, (OUT_X, YA, OUT_Z), (1, 0, 0), (0, 1, 0), (0, 0, 1), XB - OUT_X, TH, OUT_X - XA, (True, False, True), carve=(9.3, 0.85, 3.1))
    displaced_face("salida_lado", rock_side, hgeo, (OUT_X, YA, WALL_Z), (0, 0, 1), (0, 1, 0), (-1, 0, 0), OUT_Z - WALL_Z, TH, 0.0, (True, True, True), uw=OUT_X_SIDE)
    # tapa superior (cierra el volumen visto desde arriba / camara libre)
    for nm, (x0, x1, z0, z1) in dict(tapa_a=(XA, OUT_X, WALL_Z, WALL_Z - 6.0), tapa_b=(OUT_X, XB, OUT_Z, WALL_Z - 6.0)).items():
        v = np.array([L((x0, YB, z0)), L((x1, YB, z0)), L((x1, YB, z1)), L((x0, YB, z1))])
        me = C.make_mesh(nm, v, [(0, 1, 2), (0, 2, 3)], None, [(0.0, 0.5), (0.3, 0.5), (0.3, 0.7), (0.0, 0.7)], [rock], smooth=False)
        col.objects.link(bpy.data.objects.new(nm, me))

    # --- metal: puerta con marco, placa de umbral
    metal = metal_material()
    conc = concrete_material()
    dirt = dirt_material()
    bm = bmesh.new()
    dx, dz = 9.3, OUT_Z                 # eje de la puerta sobre el plano de la salida
    fr_w, fr_t = 0.24, 0.30
    door_w, door_h = 0.80, 2.35
    # marco grueso (dos jambas, dintel, umbral) que sobresale de la roca; hoja hundida con paneles
    bm_box(bm, (dx - door_w / 2 - fr_w / 2, door_h / 2 + 0.1, dz + fr_t / 2 - 0.05), (fr_w, door_h + 0.2, fr_t), 0.03)
    bm_box(bm, (dx + door_w / 2 + fr_w / 2, door_h / 2 + 0.1, dz + fr_t / 2 - 0.05), (fr_w, door_h + 0.2, fr_t), 0.03)
    bm_box(bm, (dx, door_h + 0.2 + fr_w / 2, dz + fr_t / 2 - 0.05), (door_w + 2 * fr_w, fr_w, fr_t), 0.03)
    bm_box(bm, (dx, 0.04, dz + fr_t / 2 - 0.05), (door_w + 2 * fr_w, 0.08, fr_t + 0.06), 0.02)
    bm_box(bm, (dx - door_w / 2 + 0.01, door_h / 2 + 0.1, dz + 0.04), (0.04, door_h + 0.2, 0.04), 0.0)      # cerco interior
    bm_box(bm, (dx, door_h / 2 + 0.08, dz + 0.02), (door_w, door_h, 0.05), 0.01)                          # hoja hundida
    for yy in (0.6, 1.25, 1.9):
        bm_box(bm, (dx, yy, dz + 0.06), (door_w - 0.18, 0.5, 0.02), 0.008)
    bm_box(bm, (dx + door_w / 2 - 0.12, 1.05, dz + 0.1), (0.05, 0.05, 0.08), 0.008)                       # tirador
    # placa de umbral oscura delante (rampa baja)
    bm_box(bm, (dx - 0.45, 0.03, dz + 0.9), (1.0, 0.06, 1.5), 0.01)
    C.add_bm("puerta", bm, metal, col, uv_scale=1.0)

    # --- desagüe de hormigon con reja, tuberia y goteo (al pie de la pared, donde llega el estanque)
    cx, cz = 6.9, WALL_Z
    bm = bmesh.new()
    # canal de hormigon en rampa hacia el estanque (hecho con cajas escalonadas muy bajas que siguen la pendiente) + muretes + labio
    for i in range(6):
        zz = cz + 0.15 + i * 0.30
        yy = 0.0 - i * 0.06
        bm_box(bm, (cx, yy - 0.10, zz), (1.0, 0.24, 0.34), 0.02)
    bm_box(bm, (cx - 0.56, -0.03, cz + 0.85), (0.14, 0.26, 1.9), 0.025)
    bm_box(bm, (cx + 0.56, -0.03, cz + 0.85), (0.14, 0.26, 1.9), 0.025)
    bm_box(bm, (cx, -0.30, cz + 1.95), (1.14, 0.12, 0.22), 0.03)                  # labio al agua
    C.add_bm("desague", bm, conc, col, uv_scale=1.0)
    bm = bmesh.new()
    for i in range(7):                                                            # reja sobre la rampa
        bm_box(bm, (cx - 0.39 + i * 0.13, -0.02 - 0.5 * 0.06 * 0, cz + 0.85), (0.028, 0.03, 1.55), 0.004)
    bm_box(bm, (cx, 0.03, cz + 0.2), (0.8, 0.03, 0.04), 0.004)
    bm_box(bm, (cx, -0.14, cz + 1.6), (0.8, 0.03, 0.04), 0.004)
    bm_cyl(bm, (cx - 0.05, 0.78, cz + 0.22), 0.09, 0.5, "z", 18)                   # tuberia que sale de la roca
    bm_cyl(bm, (cx - 0.05, 0.78, cz + 0.44), 0.12, 0.07, "z", 18)                  # brida
    bm_cyl(bm, (cx - 0.05, 0.78, cz + 0.47), 0.075, 0.05, "z", 18)                 # boca
    C.add_bm("tuberia", bm, metal, col, uv_scale=1.0)
    # goteo: hilo fino de agua y gotas
    gm = water_mat()
    bm = bmesh.new()
    bm_box(bm, (cx - 0.05, 0.40, cz + 0.5), (0.022, 0.70, 0.022), 0.0)
    for i, y in enumerate((0.62, 0.28, 0.05)):
        bm_box(bm, (cx - 0.05, y, cz + 0.52), (0.035, 0.045, 0.035), 0.012)
    C.add_bm("goteo", bm, gm, col, uv_scale=1.0)

    # --- borde de tierra al pie de la pared (cinta irregular que sigue la altura real del terreno)
    try:
        T0 = C.Terrain(TERRAIN)
        # el GLB se modela en coordenadas v1 y el .dmap lo escala: la altura del terreno nuevo se lee en la posicion final
        T = lambda x, z: np.asarray(T0(POS[0] + SX * (np.asarray(x) - X0), POS[2] + SZ * (np.asarray(z) - Z0))) / SY  # noqa: E731
    except Exception as ex:                      # sin terreno: plano
        print("[acantilado] sin terreno:", ex)
        T = lambda x, z: np.zeros_like(np.asarray(x, float))  # noqa: E731
    step = 0.1
    xs = np.arange(XA, XB + 1e-6, step)
    nvv = 15
    ts = np.linspace(0, 1, nvv)
    X = np.repeat(xs[None, :], nvv, 0)
    nz1 = np.interp(xs, np.arange(XA, XB, 0.4), np.random.default_rng(3).random(len(np.arange(XA, XB, 0.4))))
    depth = 0.55 + 0.6 * C.vnoise(1, len(xs), 1, int((XB - XA) / 0.8), 61)[0]
    zbase = np.where(xs < OUT_X, WALL_Z, OUT_Z)
    Z = zbase[None, :] + ts[:, None] * depth[None, :]
    h0 = np.asarray(T(X, Z))
    bump = (C.vnoise(nvv, len(xs), 3, int((XB - XA) / 0.7), 62) - 0.5) * 0.1
    Y = h0 + 0.015 + (0.26 * (1 - ts[:, None]) ** 2 * (0.6 + 0.8 * C.vnoise(nvv, len(xs), 2, int((XB - XA) / 1.1), 63))) + bump * (1 - ts[:, None])
    Y[-1] = h0[-1] - 0.02
    P = np.stack([X, Y, Z], -1)
    verts = np.array([L(p) for p in P.reshape(-1, 3)])
    uv = np.stack([P[..., 0] / 2.0, P[..., 2] / 2.0], -1).reshape(-1, 2)
    f = C.grid_faces(len(xs), nvv)
    # quita celdas bajo el nivel del agua (el estanque) y las que quedan dentro de la salida
    cen = verts[f].mean(1)
    wet = np.asarray(T(cen[:, 0] + X0, cen[:, 2] + Z0)) < -0.12
    wet |= (np.abs(cen[:, 0] + X0 - cx) < 0.95) & (cen[:, 2] + Z0 < WALL_Z + 1.0)
    f = f[~wet]
    me = C.make_mesh("borde_tierra", verts, f, None, uv, [dirt])
    o = bpy.data.objects.new("borde_tierra", me)
    col.objects.link(o)
    me.update()
    nb = np.array(C.B((0, 1, 0)))
    if sum(np.dot(np.array(p.normal), nb) for p in me.polygons[:100]) < 0:
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.reverse_faces(bm, faces=bm.faces)
        bm.to_mesh(me)
        bm.free()

    # --- colisiones (cajas simples; el resto del mapa ya tiene COL_pared)
    for nm, (x0, x1, z0, z1) in dict(COL_acantilado_a=(XA, OUT_X, WALL_Z - 2.0, WALL_Z + 0.05), COL_acantilado_b=(OUT_X, XB, WALL_Z - 2.0, OUT_Z + 0.05)).items():
        bm = bmesh.new()
        bm_box(bm, ((x0 + x1) / 2, (YA + YB) / 2, (z0 + z1) / 2), (x1 - x0, YB - YA, z1 - z0), 0.0)
        me = bpy.data.meshes.new(nm)
        bm.to_mesh(me)
        bm.free()
        col.objects.link(bpy.data.objects.new(nm, me))
    C.export(col, OUT)
    print(f"entity acantilado model {PR.GLB_REL}/obj/acantilado.glb\n  pos {POS[0]:.3f} {POS[1]:.3f} {POS[2]:.3f}\n  scale {SX:.4f} {SY:.4f} {SZ:.4f}\n  prop collide col\n", flush=True)


main()
