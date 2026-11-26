"""Caseta negra de chapa del claro (replica de la foto de referencia): cuerpo biselado con puerta abierta oscura + interior,
tablones en X en el techo, marcos/herrajes/remaches, rotulo naranja "I M BA" inclinado y tuberias laterales.
Texturas procedurales nitidas (2048): albedo + normal + ORM (G rugosidad, B metal; AO horneada en el albedo).

  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude \\
     org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/obj_caseta_negra.py -- [out=<carpeta>] [dmap=<ruta|none>] [tex=2048] [dump=<carpeta png>]

Salida: <out>/obj/caseta_negra.glb (origen = centro de la base, +Y arriba, frente/puerta = +Z), y la entidad `caseta_negra` en el .dmap
(pos/rot medidos de la foto con tools/blender/photo_ref.py, igual que make_map.box_from_photo).
Modelado en coordenadas del motor (X, Y arriba, Z sur) y convertido a Blender con (x,-z,y); el exportador (+Y up) lo deshace.
"""
import math
import os
import re
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import photo_ref as PR  # noqa: E402

ARGS = dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)
OUT = ARGS.get("out", "/home/deck/DSTS-textures/maps")
DMAP = ARGS.get("dmap", "none")     # ruta del .dmap a actualizar en sitio; por defecto solo se emite el bloque `entity` (lo fusiona build_map.py)
RES = int(ARGS.get("tex", 2048))
DUMP = ARGS.get("dump", "")
NAME = "caseta_negra"
TARGET_N = PR.TARGET_N
rng = np.random.default_rng(11)


# ----------------------------------------------------------------------------------------------------------------
# Medidas sobre la foto (interseccion rayo-plano, camara calibrada)
# ----------------------------------------------------------------------------------------------------------------
def gnd(px, py, plane=0.0):
    return PR.unproject(float(px), float(py), TARGET_N, plane_y=plane)


def solve_height(base, py):
    lo, hi = 0.0, 8.0
    for _ in range(40):
        mid = (lo + hi) / 2
        p, _ = PR.project(base + np.array([0, mid, 0]), TARGET_N)
        if p[1] > py:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


def measure(fbl, ftl, ftr, btl):
    g = gnd(*fbl)
    h = solve_height(g, ftl[1])
    a, b, c = gnd(*ftl, plane=h), gnd(*ftr, plane=h), gnd(*btl, plane=h)
    e = b - a
    w = float(np.hypot(e[0], e[2]))
    yaw = math.degrees(math.atan2(-e[2], e[0]))
    ex = np.array([e[0], e[2]]) / w
    nz = np.array([-ex[1], ex[0]])
    if nz[1] < 0:
        nz = -nz
    d = float(abs(np.dot(np.array([c[0] - a[0], c[2] - a[2]]), nz)))
    ctr = np.array([a[0], a[2]]) + ex * w / 2 - nz * d / 2
    return dict(x=float(ctr[0]), z=float(ctr[1]), w=w, d=d, h=h, yaw=yaw)


INFO0 = measure(fbl=(150, 377), ftl=(149, 265), ftr=(260, 255), btl=(125, 206))      # medida simple (caja rectangular de make_map)
# Ajuste por minimos cuadrados de una caja rigida a 6 esquinas medidas en la foto (cuadricula 6x; RMS 3 px; ver obj_caseta_negra_fit en notas):
# la medida simple da un paralelogramo (yaw 9.9 frente / 22 lateral); el ajuste rigido da yaw 15.8.
# Camara v1 (pitch 35/fov 35): INFO = dict(x=-3.017, z=-18.136, w=1.904, d=2.034, h=2.19, yaw=15.85). Con la camara actual (photo_ref.CAM) se vuelve a
# ajustar la misma caja rigida a los mismos pixeles (8 esquinas de la caja v1 proyectadas con la camara v1; RMS 2,4 px):
INFO = dict(x=-3.111, z=-17.027, w=1.990, d=1.920, h=2.343, yaw=13.15)
W_, H_, D_ = INFO["w"], INFO["h"], INFO["d"]
print(f"[caseta] medidas: {INFO}")


# ----------------------------------------------------------------------------------------------------------------
# Texturas procedurales
# ----------------------------------------------------------------------------------------------------------------
def fn(n, beta, seed, ax=1.0, ay=1.0, m=None):
    """Ruido 'rosa' periodico (FFT), normalizado a media 0 y desviacion 1. ay grande -> vetas verticales."""
    r = np.random.default_rng(seed)
    m = m or n
    w = r.standard_normal((n, m)).astype(np.float32)
    F = np.fft.rfft2(w)
    fy = np.fft.fftfreq(n)[:, None] * ay
    fx = np.fft.rfftfreq(m)[None, :] * ax
    f = np.sqrt(fx * fx + fy * fy)
    f[0, 0] = 1.0
    F *= f ** (-beta)
    F[0, 0] = 0
    o = np.fft.irfft2(F, s=(n, m)).astype(np.float32)
    return (o - o.mean()) / (o.std() + 1e-9)


def sstep(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def scratches(n, count, lmin, lmax, seed, w=1):
    r = np.random.default_rng(seed)
    s = np.zeros((n, n), np.float32)
    for _ in range(count):
        L = int(r.integers(lmin, lmax))
        x0, y0 = r.uniform(0, n, 2)
        a = r.normal(math.pi / 2, 0.5) if r.random() < 0.6 else r.uniform(0, math.pi)
        t = np.arange(L)
        xs = (x0 + t * math.cos(a)).astype(int) % n
        ys = (y0 + t * math.sin(a)).astype(int) % n
        v = r.uniform(0.3, 1.0)
        for dx in range(w):
            s[(ys + dx) % n, xs] = np.maximum(s[(ys + dx) % n, xs], v)
    return s


def blur(a, k):
    F = np.fft.rfft2(a)
    fy = np.fft.fftfreq(a.shape[0])[:, None]
    fx = np.fft.rfftfreq(a.shape[1])[None, :]
    F *= np.exp(-(fx * fx + fy * fy) * (k * 2.2) ** 2)
    return np.fft.irfft2(F, s=a.shape).astype(np.float32)


def to_normal(h, strength, tile=True):
    gy, gx = np.gradient(h)
    nx, ny = -gx * strength, gy * strength          # v hacia abajo en la imagen: glTF +Y arriba -> signo de gy ya invertido
    nz = np.ones_like(nx)
    l = np.sqrt(nx * nx + ny * ny + nz * nz)
    return np.stack([nx / l, ny / l, nz / l], -1) * 0.5 + 0.5


def srgb(c):
    return np.array(c, np.float32) / 255.0


def mkimg(name, arr, linear=False):
    h, w = arr.shape[:2]
    a = np.concatenate([np.clip(arr, 0, 1), np.ones((h, w, 1), np.float32)], -1).astype(np.float32)
    im = bpy.data.images.new(name, w, h, alpha=False)
    im.colorspace_settings.name = "Non-Color" if linear else "sRGB"       # ANTES de escribir los pixeles (docs/BLENDER.md)
    im.pixels.foreach_set(np.ascontiguousarray(a[::-1]).ravel())            # Blender: fila 0 abajo
    im.pack()
    if DUMP:
        os.makedirs(DUMP, exist_ok=True)
        im.filepath_raw = os.path.join(DUMP, f"{name}.png")
        im.file_format = "PNG"
        im.save()
    return im


def material(name, alb, nrm=None, orm=None, metal=0.0, rough=0.9):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    b = nt.nodes["Principled BSDF"]
    b.inputs["Metallic"].default_value = metal
    b.inputs["Roughness"].default_value = rough
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = alb
    nt.links.new(t.outputs["Color"], b.inputs["Base Color"])
    if orm is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = orm
        sp = nt.nodes.new("ShaderNodeSeparateColor")
        nt.links.new(t.outputs["Color"], sp.inputs["Color"])
        nt.links.new(sp.outputs["Green"], b.inputs["Roughness"])
        nt.links.new(sp.outputs["Blue"], b.inputs["Metallic"])
    if nrm is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = nrm
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nt.links.new(t.outputs["Color"], nm.inputs["Color"])
        nt.links.new(nm.outputs["Normal"], b.inputs["Normal"])
    m.use_backface_culling = False
    return m


def metal_set(n, base, seed, rust=0.4, rough=0.55, metal=0.35, nstr=2.2, streak=0.35, wear_tint=None, nscr=260, dust=0.0, mot=0.5):
    """Chapa/pintura desgastada: albedo (sRGB), normal y ORM."""
    g = 0.5 * fn(n, 1.3, seed) + 0.3 * fn(n, 0.55, seed + 1) + 0.2 * fn(n, 2.0, seed + 2)
    blot = fn(n, 1.25, seed + 3)
    vet = fn(n, 1.4, seed + 4, ax=1.0, ay=14.0)
    rm = sstep(1.0, 2.0, fn(n, 1.3, seed + 5) + 0.6 * vet) * rust
    sc = blur(scratches(n, nscr, 30, 160, seed + 6), 0.6)
    sc = np.clip(sc * 1.6, 0, 1)
    pits = sstep(2.1, 3.0, fn(n, 0.3, seed + 7)) * 0.9
    base = srgb(base)
    col = base[None, None] * np.exp(0.3 * g[..., None] + mot * 1.0 * blot[..., None] - streak * 0.6 * vet[..., None])
    if dust > 0:       # polvo claro: manchas anchas y motas finas (sobre base casi negra aportan el contraste de la foto)
        dp = sstep(0.9, 2.2, fn(n, 1.1, seed + 11)) * 0.7 + sstep(2.0, 3.0, fn(n, 0.25, seed + 12)) * 1.0 + sstep(1.2, 2.6, vet) * 0.5
        col = col + srgb((62, 54, 42))[None, None] * (dust * np.clip(dp, 0, 1.4))[..., None] * (0.6 + 0.4 * g[..., None])
    rustc = srgb((60, 28, 12))
    col = col * (1 - 0.6 * rm[..., None]) + rustc[None, None] * 0.6 * rm[..., None] * (1 + 0.25 * g[..., None])
    wt = srgb(wear_tint or (96, 90, 80))
    col = col * (1 - 0.5 * sc[..., None]) + wt[None, None] * 0.5 * sc[..., None]
    col = col * (1 - 0.55 * pits[..., None])
    h = 0.5 * g + 0.25 * blot - 1.2 * sc - 1.0 * pits + 0.8 * rm * fn(n, 0.8, seed + 8)
    nrm = to_normal(h, nstr)
    rough_m = np.clip(rough + 0.08 * g + 0.18 * rm + 0.1 * blot - 0.25 * sc, 0.2, 1.0)
    metal_m = np.clip(metal * (1 - 0.9 * rm) + 0.3 * sc - 0.15 * (blot > 1), 0, 1)
    ao = 1 - 0.35 * pits
    col = col * ao[..., None]
    orm = np.stack([ao, rough_m, metal_m], -1)
    return np.clip(col, 0, 1), nrm.astype(np.float32), orm.astype(np.float32)


def half_res(a):
    return a[::2, ::2] if a.shape[0] >= 2048 else a


# --- letras del rotulo (barras con AA) en la textura de la placa ---------------------------------------------------
def bar(mask, p0, p1, wd, ppm):
    """Barra de ancho wd (m) entre p0 y p1 (m, plano de la placa); mask float (h,w); ppm px por metro."""
    h, w = mask.shape
    p0 = np.array(p0, np.float64) * ppm
    p1 = np.array(p1, np.float64) * ppm
    hw = wd * ppm / 2
    x0, x1 = int(max(min(p0[0], p1[0]) - hw - 3, 0)), int(min(max(p0[0], p1[0]) + hw + 3, w))
    y0, y1 = int(max(min(p0[1], p1[1]) - hw - 3, 0)), int(min(max(p0[1], p1[1]) + hw + 3, h))
    yy, xx = np.mgrid[y0:y1, x0:x1].astype(np.float64)
    xx += 0.5
    yy += 0.5
    d = p1 - p0
    L = float(np.hypot(*d))
    ux, uy = d / L
    t = (xx - p0[0]) * ux + (yy - p0[1]) * uy
    s = -(xx - p0[0]) * uy + (yy - p0[1]) * ux
    a = np.clip(hw - np.abs(s) + 0.5, 0, 1) * np.clip(t + 0.5, 0, 1) * np.clip(L - t + 0.5, 0, 1)
    mask[y0:y1, x0:x1] = np.maximum(mask[y0:y1, x0:x1], a.astype(np.float32))


def rotulo_set(n, PL, PH):
    """Placa 'I M BA': PL x PH metros, imagen n x round(n*PH/PL). v de la imagen hacia abajo; y=0 arriba."""
    w = n
    h = int(round(n * PH / PL))
    ppm = w / PL
    img_h = h
    # fondo: chapa negra-parda
    g = 0.5 * fn(w, 1.3, 91, m=w)[:img_h, :w] if False else None
    f1 = fn(max(w, h), 1.3, 91)[:h, :w]
    f2 = fn(max(w, h), 2.4, 92)[:h, :w]
    f3 = fn(max(w, h), 0.5, 93)[:h, :w]
    vet = fn(max(w, h), 1.4, 94, ay=14.0)[:h, :w]
    base = srgb((11, 8, 4))
    col = base[None, None] * (1 + 0.14 * f1[..., None] + 0.3 * f2[..., None] + 0.08 * f3[..., None] - 0.1 * vet[..., None])
    # letras y subrayado (en metros; origen arriba-izquierda; la placa mide PL x PH)
    m = np.zeros((h, w), np.float32)
    cy = PH * 0.46
    hh = 0.19
    sw = 0.064
    top, bot = cy - hh / 2, cy + hh / 2
    # I: barra corta paralela al borde largo (tal como aparece en la foto)
    bar(m, (0.06, cy), (0.25, cy), 0.066, ppm)
    # M
    x = 0.54
    wM = 0.25
    bar(m, (x, bot), (x, top), sw, ppm)
    bar(m, (x + wM, bot), (x + wM, top), sw, ppm)
    bar(m, (x + sw * .3, top), (x + wM / 2, cy + 0.01), sw * 0.9, ppm)
    bar(m, (x + wM - sw * .3, top), (x + wM / 2, cy + 0.01), sw * 0.9, ppm)
    # B
    x = 0.95
    wB = 0.15
    bar(m, (x, top - sw / 2), (x, bot + sw / 2), sw, ppm)
    for yb in (top, cy, bot):
        bar(m, (x, yb), (x + wB * 0.85, yb), sw * 0.9, ppm)
    bar(m, (x + wB * 0.85, top), (x + wB * 0.85, cy), sw * 0.9, ppm)
    bar(m, (x + wB * 0.85, cy), (x + wB * 0.85, bot), sw * 0.9, ppm)
    # A
    x = 1.14
    wA = 0.17
    bar(m, (x, bot), (x + wA / 2, top), sw, ppm)
    bar(m, (x + wA, bot), (x + wA / 2, top), sw, ppm)
    bar(m, (x + wA * 0.22, cy + hh * 0.2), (x + wA * 0.78, cy + hh * 0.2), sw * 0.8, ppm)
    # subrayado naranja cerca del borde inferior
    bar(m, (0.28, PH - 0.05), (PL - 0.08, PH - 0.05), 0.016, ppm)
    # desgaste de la pintura
    wearn = fn(max(w, h), 1.6, 95)[:h, :w] + 0.6 * fn(max(w, h), 0.5, 96)[:h, :w]
    paint = m * sstep(-1.55, -0.55, wearn)
    # sombras de polvo
    orange = srgb((175, 108, 0)) * (1 + 0.1 * f1[..., None] - 0.12 * f2[..., None])
    col = col * (1 - paint[..., None]) + orange * paint[..., None]
    # bordes de la placa: chapa vista clara
    yy, xx = np.mgrid[:h, :w]
    ed = np.minimum(np.minimum(xx, w - 1 - xx), np.minimum(yy, h - 1 - yy)) / ppm
    edge = sstep(0.012, 0.0, ed)
    col = col * (1 - 0.5 * edge[..., None]) + srgb((84, 74, 60)) * 0.5 * edge[..., None]
    # oxido y rayas
    rm = sstep(1.0, 2.0, fn(max(w, h), 2.0, 97)[:h, :w] + 0.5 * vet) * 0.5
    col = col * (1 - 0.5 * rm[..., None]) + srgb((80, 38, 16)) * 0.5 * rm[..., None]
    sc = np.clip(blur(scratches(max(w, h), 90, 30, 140, 98)[:h, :w], 0.6) * 1.6, 0, 1)
    col = col * (1 - 0.4 * sc[..., None]) + srgb((92, 84, 72)) * 0.4 * sc[..., None]
    hmap = 0.4 * f1 + 0.2 * f2 + 1.2 * paint - 1.0 * sc + 0.4 * edge
    nrm = to_normal(hmap, 2.4)
    rough = np.clip(0.55 + 0.1 * f1 - 0.1 * paint + 0.2 * rm - 0.2 * sc, 0.2, 1)
    metal = np.clip(0.3 * (1 - paint) * (1 - rm) + 0.2 * sc, 0, 1)
    orm = np.stack([np.ones_like(rough), rough, metal], -1)
    return np.clip(col, 0, 1).astype(np.float32), nrm.astype(np.float32), orm.astype(np.float32)


# ----------------------------------------------------------------------------------------------------------------
# Geometria
# ----------------------------------------------------------------------------------------------------------------
MATS = {}
MAT_ORDER = []


def mat_index(key):
    if key not in MAT_ORDER:
        MAT_ORDER.append(key)
    return MAT_ORDER.index(key)


def uv_box(bm, uv, tile, off=(0.0, 0.0)):
    """UV por proyeccion en cajas (eje dominante de la normal) en metros / tile."""
    for f in bm.faces:
        n = f.normal
        ax = max(range(3), key=lambda i: abs(n[i]))
        for lp in f.loops:
            c = lp.vert.co
            if ax == 0:
                u, v = c.z, c.y
            elif ax == 1:
                u, v = c.x, c.z
            else:
                u, v = c.x, c.y
            lp[uv].uv = (u / tile + off[0], v / tile + off[1])


def new_part():
    bm = bmesh.new()
    uv = bm.loops.layers.uv.new("UVMap")
    return bm, uv


def merge(dst, duv, src, suv, mi, smooth=False):
    vm = {}
    for v in src.verts:
        vm[v] = dst.verts.new(v.co)
    for f in src.faces:
        nf = dst.faces.new([vm[v] for v in f.verts])
        nf.material_index = mi
        nf.smooth = smooth
        for a, b in zip(nf.loops, f.loops):
            a[duv].uv = b[suv].uv


def part_box(size, pos=(0, 0, 0), roty=0.0, rotz=0.0, rotx=0.0, bevel=0.0, seg=2, tile=2.4, off=None):
    bm, uv = new_part()
    bmesh.ops.create_cube(bm, size=1.0)
    for v in bm.verts:
        v.co = Vector((v.co.x * size[0], v.co.y * size[1], v.co.z * size[2]))
    if bevel > 0:
        bmesh.ops.bevel(bm, geom=list(bm.edges), offset=min(bevel, min(size) * 0.45), segments=seg, profile=0.6, affect="EDGES")
    bm.normal_update()
    r = np.random.default_rng(abs(hash((tuple(size), tuple(pos)))) % (2 ** 32))
    uv_box(bm, uv, tile, off or (float(r.random()), float(r.random())))
    M = Matrix.Translation(pos) @ Matrix.Rotation(math.radians(roty), 4, "Y") @ Matrix.Rotation(math.radians(rotz), 4, "Z") @ Matrix.Rotation(math.radians(rotx), 4, "X")
    bmesh.ops.transform(bm, matrix=M, verts=bm.verts)
    return bm, uv


def part_lathe(profile, pos=(0, 0, 0), rotx=0.0, rotz=0.0, seg=20, tile=1.0, uscale=1.0):
    """Solido de revolucion alrededor de Y: profile = [(radio, y), ...] (de abajo a arriba; r=0 cierra)."""
    bm, uv = new_part()
    rings = []
    for (r, y) in profile:
        if r <= 1e-6:
            rings.append(bm.verts.new((0, y, 0)))
        else:
            rings.append([bm.verts.new((r * math.cos(2 * math.pi * i / seg), y, -r * math.sin(2 * math.pi * i / seg))) for i in range(seg)])
    for k in range(len(profile) - 1):
        a, b = rings[k], rings[k + 1]
        for i in range(seg):
            j = (i + 1) % seg
            u0, u1 = i / seg * uscale, (i + 1) / seg * uscale
            v0, v1 = profile[k][1] / tile, profile[k + 1][1] / tile
            if isinstance(a, list) and isinstance(b, list):
                vs, uvs = [a[i], a[j], b[j], b[i]], [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
            elif isinstance(a, list):
                vs, uvs = [a[i], a[j], b], [(u0, v0), (u1, v0), ((u0 + u1) / 2, v1)]
            else:
                vs, uvs = [a, b[j], b[i]], [((u0 + u1) / 2, v0), (u1, v1), (u0, v1)]
            try:
                f = bm.faces.new(vs)
            except ValueError:
                continue
            for lp, t in zip(f.loops, uvs):
                lp[uv].uv = t
    bm.normal_update()
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    M = Matrix.Translation(pos) @ Matrix.Rotation(math.radians(rotz), 4, "Z") @ Matrix.Rotation(math.radians(rotx), 4, "X")
    bmesh.ops.transform(bm, matrix=M, verts=bm.verts)
    return bm, uv


def build():
    n = RES
    # ---- materiales -------------------------------------------------------------------------------------------
    c, nr, orm = metal_set(n, (12, 9, 4), 1, rust=0.05, rough=1.0, metal=0.0, nscr=300, dust=0.12, mot=0.4)
    M = {}
    M["chapa"] = material("caseta_chapa", mkimg("caseta_chapa_alb", c), mkimg("caseta_chapa_nrm", nr, True), mkimg("caseta_chapa_orm", half_res(orm), True))
    c, nr, orm = metal_set(1024, (15, 8, 1), 61, rust=0.05, rough=1.0, metal=0.0, nscr=100, dust=0.2, mot=0.5)
    M["tablon"] = material("caseta_tablon", mkimg("caseta_tablon_alb", c), mkimg("caseta_tablon_nrm", nr, True), mkimg("caseta_tablon_orm", orm, True))
    c, nr, orm = metal_set(1024 if n >= 2048 else n, (18, 24, 22), 21, rust=0.25, rough=1.0, metal=0.0, nscr=120, wear_tint=(120, 112, 90), streak=0.5)
    M["marco"] = material("caseta_marco", mkimg("caseta_marco_alb", c), mkimg("caseta_marco_nrm", nr, True), mkimg("caseta_marco_orm", orm, True))
    c, nr, orm = metal_set(1024 if n >= 2048 else n, (40, 22, 13), 31, rust=0.7, rough=1.0, metal=0.0, nscr=60, wear_tint=(120, 90, 70), streak=0.8)
    M["oxido"] = material("caseta_oxido", mkimg("caseta_oxido_alb", c), mkimg("caseta_oxido_nrm", nr, True), mkimg("caseta_oxido_orm", orm, True))
    c, nr, orm = metal_set(1024 if n >= 2048 else n, (42, 42, 37), 41, rust=0.15, rough=1.0, metal=0.0, nscr=60, wear_tint=(130, 130, 120), streak=0.9)
    M["gris"] = material("caseta_tubo_gris", mkimg("caseta_gris_alb", c), mkimg("caseta_gris_nrm", nr, True), mkimg("caseta_gris_orm", orm, True))
    # interior: suelo de tierra parda + paredes casi negras
    f1, f2 = fn(1024, 1.4, 51), fn(1024, 2.4, 52)
    ic = np.where((np.mgrid[:1024, :1024][0] > 0)[..., None], srgb((24, 19, 14))[None, None] * (1 + 0.25 * f1[..., None] + 0.3 * f2[..., None]), 0)
    M["interior"] = material("caseta_interior", mkimg("caseta_interior_alb", np.clip(ic * 1.6, 0, 1)), mkimg("caseta_interior_nrm", to_normal(0.5 * f1, 1.5), True), rough=0.95)
    pc = srgb((8, 7, 5))[None, None] * (1 + 0.3 * f2[..., None])
    M["interior_pared"] = material("caseta_interior_pared", mkimg("caseta_ipared_alb", np.clip(pc, 0, 1)), None, None, metal=1.0, rough=0.9)
    PL, PH = 1.80, 0.34
    c, nr, orm = rotulo_set(n, PL, PH)
    M["rotulo"] = material("caseta_rotulo", mkimg("caseta_rotulo_alb", c), mkimg("caseta_rotulo_nrm", nr, True), mkimg("caseta_rotulo_orm", orm, True))
    return M, (PL, PH)


def build_geometry(M, plate):
    PL, PH = plate
    W, H, D = W_, H_, D_
    bm = bmesh.new()
    uv = bm.loops.layers.uv.new("UVMap")
    order = ["chapa", "marco", "oxido", "gris", "interior", "rotulo", "interior_pared", "tablon"]

    def add(part, key, smooth=False):
        merge(bm, uv, part[0], part[1], order.index(key), smooth)
        part[0].free()

    # ---- cuerpo: caja biselada con la puerta y el interior por booleana ------------------------------------------
    dw, dh, dsill = 0.76, 1.08, 0.12
    dx = -W / 2 + 0.50 * W            # centro de la puerta (desde la izquierda 0.55 W)
    ddepth = 1.15
    body_bm, body_uv = part_box((W, H, D), (0, H / 2, 0), bevel=0.035, seg=2)
    me = bpy.data.meshes.new("body_tmp")
    # a Blender (x,-z,y)
    def to_blender(bmx):
        for v in bmx.verts:
            v.co = Vector((v.co.x, -v.co.z, v.co.y))
    to_blender(body_bm)
    body_bm.to_mesh(me)
    body_bm.free()
    ob = bpy.data.objects.new("body_tmp", me)
    bpy.context.scene.collection.objects.link(ob)
    cut_bm, _ = part_box((dw, dh, ddepth + 0.2), (dx, dsill + dh / 2, D / 2 - ddepth / 2 + 0.1), bevel=0.0)
    to_blender(cut_bm)
    cme = bpy.data.meshes.new("cut_tmp")
    cut_bm.to_mesh(cme)
    cut_bm.free()
    cob = bpy.data.objects.new("cut_tmp", cme)
    bpy.context.scene.collection.objects.link(cob)
    md = ob.modifiers.new("b", "BOOLEAN")
    md.operation = "DIFFERENCE"
    md.object = cob
    md.solver = "EXACT"
    bpy.context.view_layer.objects.active = ob
    ob.select_set(True)
    bpy.ops.object.modifier_apply(modifier="b")
    bb = bmesh.new()
    bb.from_mesh(ob.data)
    for v in bb.verts:                  # de vuelta a coordenadas del motor
        v.co = Vector((v.co.x, v.co.z, -v.co.y))
    bb.normal_update()
    buv = bb.loops.layers.uv.verify()
    # material por cara (interior = caras con centro dentro de la cavidad y por detras del plano frontal)
    x0, x1 = dx - dw / 2 - 1e-3, dx + dw / 2 + 1e-3
    y0, y1 = dsill - 1e-3, dsill + dh + 1e-3
    z0, z1 = D / 2 - ddepth - 1e-3, D / 2 - 1e-3
    for f in bb.faces:
        c = f.calc_center_median()
        inside = x0 <= c.x <= x1 and y0 <= c.y <= y1 and z0 <= c.z <= z1
        f.material_index = order.index(("interior" if f.normal.y > 0.5 else "interior_pared") if inside else "chapa")
    # UV por proyeccion en cajas: chapa 2.4 m por tile; el interior 1.2 m
    for f in bb.faces:
        nrm = f.normal
        ax = max(range(3), key=lambda i: abs(nrm[i]))
        tile = 1.2 if f.material_index in (order.index("interior"), order.index("interior_pared")) else 2.4
        for lp in f.loops:
            c = lp.vert.co
            u, v = (c.z, c.y) if ax == 0 else ((c.x, c.z) if ax == 1 else (c.x, c.y))
            if ax == 0:
                u += 0.37
            elif ax == 1:
                v += 0.73
            lp[buv].uv = (u / tile, v / tile)
    # fusionar en el bm principal (mantiene el orden de materiales)
    vm = {v: bm.verts.new(v.co) for v in bb.verts}
    for f in bb.faces:
        try:
            nf = bm.faces.new([vm[v] for v in f.verts])
        except ValueError:
            continue
        nf.material_index = f.material_index
        nf.smooth = False
        for a, b in zip(nf.loops, f.loops):
            a[uv].uv = b[buv].uv
    bb.free()
    bpy.data.objects.remove(ob)
    bpy.data.objects.remove(cob)

    # ---- techo: marco perimetral + tablones en X + remaches ---------------------------------------------------------
    pl_t, ph = 0.11, 0.012
    inset = 0.045
    ytop = H - 0.004
    for (sx, sz, sw_, sd_) in ((0, 1, W - 2 * inset, pl_t), (0, -1, W - 2 * inset, pl_t)):
        add(part_box((sw_, ph, sd_), (0, ytop + ph / 2, sz * (D / 2 - inset - pl_t / 2)), bevel=0.0, seg=1, tile=1.2), "tablon")
    for sx in (-1, 1):
        add(part_box((pl_t, ph, D - 2 * inset - 2 * pl_t), (sx * (W / 2 - inset - pl_t / 2), ytop + ph / 2, 0), bevel=0.0, seg=1, tile=1.2), "tablon")
    iw, idp = W - 2 * inset - 2 * pl_t, D - 2 * inset - 2 * pl_t
    ang = math.degrees(math.atan2(idp, iw))
    ln = math.hypot(iw, idp) - 0.02
    for k, s in enumerate((1, -1)):
        add(part_box((ln, ph * (1.0 - 0.12 * k), 0.10), (0, ytop + ph * (1.0 - 0.12 * k) / 2, 0), roty=s * ang, bevel=0.0, seg=1, tile=1.2), "tablon")
    # juntas oscuras entre tablones (lineas finas sobre el techo) y a lo largo del marco
    def gap(size, pos, roty=0.0):
        add(part_box(size, pos, roty=roty, bevel=0.0, seg=1, tile=1.0), "interior_pared")

    ygap = ytop + ph + 0.0012
    for k, s in enumerate((1, -1)):
        off = 0.062
        hk = ph * (1.0 - 0.12 * k)
        for sg in (1,):
            cs, sn = math.cos(math.radians(s * ang)), math.sin(math.radians(s * ang))
            # perpendicular local (X', Z') de la diagonal rotada en Y: eje largo = (cos, -sin) => normal = (sin, cos)
            gap((ln, 0.0015, 0.016), (sg * off * sn, ytop + hk + 0.0008, sg * off * cs), roty=s * ang)
    for sz in (-1, 1):
        gap((W - 2 * inset - 2 * pl_t, 0.0015, 0.016), (0, ygap, sz * (D / 2 - inset - pl_t - 0.008)))
    for sx in (-1, 1):
        gap((0.016, 0.0015, D - 2 * inset - 2 * pl_t), (sx * (W / 2 - inset - pl_t - 0.008), ygap, 0))
    # labio claro del borde superior frontal (brillo del bisel en la foto)
    add(part_box((W - 0.12, 0.022, 0.02), (0, H - 0.012, D / 2 + 0.002), bevel=0.004, seg=1, tile=0.6), "gris")
    # remaches
    def rivet(p, r=0.014, hgt=0.012, key="chapa"):
        add(part_lathe([(r * 0.0, 0), (r, 0), (r, hgt * 0.5), (r * 0.8, hgt), (0.0, hgt * 1.05)], pos=p, seg=8, tile=0.2), key, smooth=True)

    for sx in (-1, 1):
        for sz in (-1, 1):
            rivet((sx * (W / 2 - inset - pl_t / 2), ytop + ph, sz * (D / 2 - inset - pl_t / 2)))
    for i in range(1, 5):
        for sz in (-1, 1):
            rivet((-W / 2 + inset + pl_t + i * (W - 2 * inset - 2 * pl_t) / 5 * 0.0 + (i - 2.5) * 0.3, ytop + ph, sz * (D / 2 - inset - pl_t / 2)))

    # ---- frente: bordes verticales, marco de la puerta y umbral ------------------------------------------------------
    zf = D / 2
    for sx in (-1, 1):
        add(part_box((0.075, H - 0.09, 0.02), (sx * (W / 2 - 0.075), H / 2 - 0.005, zf + 0.004), bevel=0.004, seg=1, tile=1.2), "chapa")
    # marco de la puerta
    fb = 0.07
    top_y = dsill + dh
    fd = 0.05
    add(part_box((fb, dh + fb, fd), (dx - dw / 2 - fb / 2 + 0.015, dsill + (dh + fb) / 2 - 0.0, zf + fd / 2 - 0.012), bevel=0.008, seg=1, tile=0.6), "marco")
    add(part_box((fb, dh + fb, fd), (dx + dw / 2 + fb / 2 - 0.015, dsill + (dh + fb) / 2 - 0.0, zf + fd / 2 - 0.012), bevel=0.008, seg=1, tile=0.6), "marco")
    add(part_box((dw + 2 * fb - 0.03, fb, fd), (dx, top_y + fb / 2, zf + fd / 2 - 0.012), bevel=0.008, seg=1, tile=0.6), "marco")
    add(part_box((dw + 2 * fb + 0.02, dsill + 0.02, 0.12), (dx, (dsill + 0.02) / 2 - 0.01, zf + 0.04), bevel=0.01, seg=1, tile=0.6), "marco")
    for sx in (-1, 1):
        for yy in (dsill + 0.25, dsill + dh * 0.55, top_y - 0.1):
            rivet((dx + sx * (dw / 2 + fb / 2 - 0.015), yy, zf + fd - 0.012), r=0.012, key="marco")
        # remaches de la chapa (boceto de la foto: tornillos en los laterales)
    for sx in (-1, 1):
        for yy in (0.18, 0.62, 1.1, 1.6, 2.05):
            rivet((sx * (W / 2 - 0.075), yy * H / 2.2, zf + 0.014))

    # ---- rotulo inclinado (colgando de un remache superior derecho) --------------------------------------------------
    ang_s = 35.0
    cx = -W / 2 + 0.54 * W
    cy_ = 0.745 * H
    plate = part_box((PL, PH, 0.028), (0, 0, 0), bevel=0.0, seg=1, tile=1.0)
    bm_p, uv_p = plate
    for f in bm_p.faces:
        for lp in f.loops:
            c = lp.vert.co
            if abs(f.normal.z) > 0.9:
                lp[uv_p].uv = ((c.x + PL / 2) / PL, (c.y + PH / 2) / PH)
            else:
                lp[uv_p].uv = (0.5, 0.995)
    bmesh.ops.transform(bm_p, matrix=Matrix.Translation((cx, cy_, zf + 0.035)) @ Matrix.Rotation(math.radians(ang_s), 4, "Z"), verts=bm_p.verts)
    add(plate, "rotulo")
    ca, sa = math.cos(math.radians(ang_s)), math.sin(math.radians(ang_s))
    def on_plate(lx, ly, z=0.05):
        return (cx + lx * ca - ly * sa, cy_ + lx * sa + ly * ca, zf + z)
    rivet(on_plate(PL / 2 - 0.07, 0.0, 0.049), r=0.02, hgt=0.02, key="gris")
    rivet(on_plate(-PL / 2 + 0.07, -0.06, 0.049), r=0.016, hgt=0.015, key="gris")

    # ---- tuberia izquierda oxidada con bridas --------------------------------------------------------------------------
    px = -W / 2 - 0.06
    pz = zf - 0.12
    add(part_lathe([(0, 0), (0.06, 0), (0.06, 1.62), (0, 1.62)], pos=(px, 0, pz), seg=18, tile=0.8), "oxido", smooth=True)
    for yy in (1.12, 1.30):
        add(part_lathe([(0, yy - 0.025), (0.095, yy - 0.025), (0.095, yy + 0.025), (0, yy + 0.025)], pos=(px, 0, pz), seg=18, tile=0.4), "oxido", smooth=True)
        for k in range(6):
            a = 2 * math.pi * k / 6
            rivet((px + 0.058 * math.cos(a), yy + 0.02, pz + 0.058 * math.sin(a)), r=0.011, hgt=0.012, key="oxido")
    add(part_box((0.08, 0.06, 0.1), (px + 0.045, 1.62, pz), bevel=0.01, seg=1, tile=0.4), "oxido")
    add(part_box((0.06, 0.1, 0.12), (-W / 2 - 0.002, 1.62 + 0.0, pz), bevel=0.01, seg=1, tile=0.4), "oxido")

    # ---- tuberia derecha gris acanalada con codo hacia la pared ------------------------------------------------------------
    qx = W / 2 + 0.17
    qz = zf - 0.55
    prof = [(0, 0), (0.085, 0)]
    y = 0.0
    top_pipe = 0.78
    while y < top_pipe:
        prof += [(0.073, y + 0.02), (0.088, y + 0.045), (0.088, y + 0.075), (0.073, y + 0.1)]
        y += 0.1
    prof += [(0.073, y), (0, y)]
    add(part_lathe(prof, pos=(qx, 0, qz), seg=20, tile=0.8), "gris", smooth=True)
    # codo: esfera aplastada + tramo horizontal hasta la pared
    ytp = y
    add(part_lathe([(0, ytp - 0.02), (0.09, ytp - 0.02), (0.1, ytp + 0.04), (0.085, ytp + 0.1), (0, ytp + 0.13)], pos=(qx, 0, qz), seg=20, tile=0.8), "gris", smooth=True)
    add(part_lathe([(0, 0), (0.07, 0), (0.07, 0.19), (0, 0.19)], pos=(qx - 0.04, ytp + 0.05, qz), rotz=90, seg=16, tile=0.8), "gris", smooth=True)
    add(part_box((0.03, 0.2, 0.2), (W / 2 + 0.012, ytp + 0.05, qz), bevel=0.006, seg=1, tile=0.6), "gris")
    # segundo tubo claro fino (se ve el codo claro por encima)
    add(part_lathe([(0, 0), (0.035, 0), (0.035, 0.55), (0, 0.55)], pos=(qx + 0.02, ytp + 0.1, qz - 0.18), seg=14, tile=0.6), "gris", smooth=True)

    # ---- zocalo/base ----------------------------------------------------------------------------------------------------
    me = bpy.data.meshes.new(NAME)
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces)) if False else None
    for v in bm.verts:
        v.co = Vector((v.co.x, -v.co.z, v.co.y))
    bm.to_mesh(me)
    bm.free()
    for k in order:
        me.materials.append(M[k])
    return me


def export(me):
    # limpiar escena
    for o in list(bpy.data.objects):
        bpy.data.objects.remove(o)
    col = bpy.context.scene.collection
    ob = bpy.data.objects.new(NAME, me)
    col.objects.link(ob)
    # colision: caja del cuerpo (en Blender: x, -z, y)
    cm = bpy.data.meshes.new("COL_caseta_negra")
    bmc = bmesh.new()
    bmesh.ops.create_cube(bmc, size=1.0)
    for v in bmc.verts:
        v.co = Vector((v.co.x * W_, v.co.y * D_, v.co.z * H_ + H_ / 2))
    bmc.to_mesh(cm)
    bmc.free()
    cob = bpy.data.objects.new("COL_caseta_negra", cm)
    col.objects.link(cob)
    os.makedirs(os.path.join(OUT, "obj"), exist_ok=True)
    path = os.path.join(OUT, "obj", NAME + ".glb")
    bpy.ops.object.select_all(action="DESELECT")
    ob.select_set(True)
    cob.select_set(True)
    bpy.context.view_layer.objects.active = ob
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=False, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=True, export_materials="EXPORT",
        export_image_format="AUTO", export_cameras=False, export_lights=False, export_extras=True)
    print(f"[caseta] GLB -> {path} ({os.path.getsize(path) // 1024} KB)")
    return path


def write_dmap(path_glb):
    PR.emit_entity(NAME, "obj/caseta_negra.glb", (INFO["x"], 0.0, INFO["z"]), INFO["yaw"], "col")
    if DMAP.lower() == "none":
        return
    rel = os.path.relpath(path_glb, os.path.dirname(DMAP))
    a = math.radians(INFO["yaw"]) / 2
    block = [f"entity {NAME} model {rel}", f"  pos {INFO['x']:.3f} 0 {INFO['z']:.3f}",
             f"  rot 0 {math.sin(a):.5f} 0 {math.cos(a):.5f}", "  prop collide col", ""]
    txt = open(DMAP).read()
    pat = re.compile(rf"entity {NAME} model[^\n]*\n(?:  [^\n]*\n)*\n?")
    if pat.search(txt):
        txt = pat.sub("\n".join(block) + "\n", txt)
    else:
        txt = txt.replace("entity inicio spawn", "\n".join(block) + "\nentity inicio spawn")
    open(DMAP, "w").write(txt)
    print(f"[caseta] dmap actualizado: {DMAP}")


if __name__ == "__main__":
    M, plate = build()
    me = build_geometry(M, plate)
    p = export(me)
    write_dmap(p)
