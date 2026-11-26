"""Genera las casas del claro (referencia de fans de Digimon Story: Time Stranger) en Blender y las exporta a GLB.

Uso (Blender 5.x sin ventana; ver docs/BLENDER.md):
  flatpak run --user --filesystem=/home/deck/DSTS-engine org.blender.Blender -b -P tools/blender/make_houses.py -- SALIDA [casa ...]
Casas: cabana_pequena cabana_ancha caseta_solar losa_hex tablon   (sin nombres: todas)

Modelado paramétrico con bmesh (sin Cycles). Texturas procedurales (numpy) conectadas a Principled BSDF con nodos
Image Texture, de modo que el exportador glTF las embebe. Unidades: metros; origen en el suelo (y=0), centro de la
planta en x=z=0; frente (puerta) hacia +Z. Se modela en coordenadas del motor/glTF (X, Y arriba, Z frente) y B()
las traduce al espacio Blender (Z arriba) justo antes de crear vértices; el exportador (+Y up) las devuelve idénticas.
"""
import math
import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Euler, Matrix, Vector

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT = argv[0] if argv else "crates/world/examples/models"
ONLY = set(argv[1:])
TEXDUMP = os.environ.get("TEX_DUMP")  # carpeta opcional donde volcar las texturas generadas

# --------------------------------------------------------------------------------------------------------------
# Convención de modelado: trabajamos con coordenadas glTF/motor (X derecha, Y arriba, Z hacia el frente) y las
# convertimos al insertar vértices en Blender (X, Y_b, Z_b) = (x, -z, y). El exportador (+Y up) lo deshace.
# --------------------------------------------------------------------------------------------------------------


def B(v):
    """Vector motor (x, y, z) -> vector Blender (x, -z, y)."""
    return Vector((v[0], -v[2], v[1]))


# --------------------------------------------------------------------------------------------------------------
# Texturas procedurales
# --------------------------------------------------------------------------------------------------------------

def vnoise(h, w, cy, cx, seed):
    """Ruido de valores periódico (tileable) con cy x cx celdas."""
    g = np.random.default_rng(seed).random((cy, cx))
    ys = np.arange(h) / h * cy
    xs = np.arange(w) / w * cx
    y0 = np.floor(ys).astype(int)
    x0 = np.floor(xs).astype(int)
    fy = ys - y0
    fx = xs - x0
    fy = fy * fy * (3 - 2 * fy)
    fx = fx * fx * (3 - 2 * fx)
    y1, x1 = (y0 + 1) % cy, (x0 + 1) % cx
    y0, x0 = y0 % cy, x0 % cx
    a, b, c, d = g[y0][:, x0], g[y0][:, x1], g[y1][:, x0], g[y1][:, x1]
    top = a * (1 - fx)[None, :] + b * fx[None, :]
    bot = c * (1 - fx)[None, :] + d * fx[None, :]
    return top * (1 - fy)[:, None] + bot * fy[:, None]


def fbm(res, cy, cx, seed, octs=3):
    out, amp, tot = 0.0, 1.0, 0.0
    for o in range(octs):
        out = out + amp * vnoise(res, res, cy * 2 ** o, cx * 2 ** o, seed + 11 * o)
        tot += amp
        amp *= 0.5
    return out / tot


def uv_grid(res):
    v, u = np.meshgrid((np.arange(res) + 0.5) / res, (np.arange(res) + 0.5) / res, indexing="ij")
    return u, v  # fila 0 = v 0 (abajo en Blender)


def sstep(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def height_to_normal(hm, strength):
    dx = (np.roll(hm, -1, 1) - np.roll(hm, 1, 1)) * 0.5
    dy = (np.roll(hm, -1, 0) - np.roll(hm, 1, 0)) * 0.5
    n = np.dstack([-dx * strength, -dy * strength, np.ones_like(hm)])
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    return n * 0.5 + 0.5


def tex_wood(res, n, base, seed, contrast=0.16, weather=0.0):
    """Tablones horizontales (n por metro) con vetas, nudos, juntas de testa y clavos. Devuelve (color, altura)."""
    rng = np.random.default_rng(seed)
    u, v = uv_grid(res)
    pid = np.floor(v * n).astype(int)
    pv = v * n - pid
    br = 1 + (rng.random(n) - 0.5) * 0.26
    tint = (rng.random((n, 3)) - 0.5) * 0.02
    ujoint = rng.random(n)
    grain = (0.5 * fbm(res, n * 5, 3, seed + 1) + 0.35 * fbm(res, n * 22, 7, seed + 2) + 0.15 * vnoise(res, res, n * 70, 5, seed + 3))
    rings = 0.5 + 0.5 * np.sin((pv * 7 + grain * 9 + rng.random(n)[pid] * 6) * math.pi)
    col = np.array(base)[None, None, :] * (br[pid] * (1 + contrast * (grain - 0.5) * 2.2 + 0.07 * (rings - 0.5)))[..., None] + tint[pid]
    # nudos
    hm = 0.5 + 0.2 * grain
    for _ in range(max(2, n)):
        ku, kv = rng.random(), rng.random()
        du = (((u - ku + 0.5) % 1.0) - 0.5) / 0.035
        dv = (((v - kv + 0.5) % 1.0) - 0.5) / 0.012
        r = np.sqrt(du * du + dv * dv)
        kn = np.exp(-r * r * 0.5)
        col *= (1 - 0.35 * kn * (0.6 + 0.4 * np.sin(r * 9)))[..., None]
        hm -= 0.12 * kn
    gap = sstep(0.0, 0.045, pv) * (1 - sstep(0.955, 1.0, pv))
    jw = np.abs(((u - ujoint[pid] + 0.5) % 1.0) - 0.5)
    joint = sstep(0.0, 0.004, jw)
    col *= (0.25 + 0.75 * gap)[..., None] * (0.35 + 0.65 * joint)[..., None]
    hm = hm * gap * (0.3 + 0.7 * joint)
    # clavos junto a la testa
    for k in range(n):
        for off in (-0.012, 0.012):
            d2 = (((u - ujoint[k] + off + 0.5) % 1.0) - 0.5) ** 2 / 0.0000025 + (pv - 0.5) ** 2 / 0.003
            nail = (pid == k) * np.exp(-d2)
            col *= (1 - 0.5 * nail)[..., None]
            hm -= 0.1 * nail
    if weather:
        w = fbm(res, 6, 6, seed + 9)
        gray = np.array([0.45, 0.42, 0.38])
        col = col * (1 - weather * w[..., None]) + gray * (weather * w[..., None]) * 0.9
    return col, hm


def tex_tiles(res, base, seed, rows=8, cols=5):
    """Tejas/pizarras solapadas. Devuelve (color, altura)."""
    rng = np.random.default_rng(seed)
    u, v = uv_grid(res)
    r = np.floor(v * rows).astype(int)
    cu = u * cols + (r % 2) * 0.5
    c = np.floor(cu).astype(int) % cols
    fu = cu - np.floor(cu)
    fv = v * rows - r
    tb = 1 + (rng.random((rows, cols)) - 0.5) * 0.45
    tt = (rng.random((rows, cols, 3)) - 0.5) * 0.012
    wear = fbm(res, 5, 5, seed + 1)
    shade = (0.62 + 0.38 * (1 - fv)) * (0.8 + 0.4 * fbm(res, 20, 20, seed + 2))
    col = np.array(base)[None, None, :] * (tb[r, c] * shade)[..., None] + tt[r, c]
    # bordes de teja: junta vertical oscura y borde inferior iluminado
    side = np.minimum(fu, 1 - fu)
    col *= (0.4 + 0.6 * sstep(0.0, 0.05, side))[..., None]
    col *= (0.35 + 0.65 * sstep(0.0, 0.06, fv))[..., None]
    col += 0.06 * (sstep(0.06, 0.1, fv) * (1 - sstep(0.1, 0.16, fv)))[..., None]
    col *= (0.85 + 0.3 * wear)[..., None]
    hm = (1 - fv * 0.8) * sstep(0.0, 0.05, side) * 0.8 + 0.1 * wear
    return col, hm


def tex_corrugated(res, ridges, base, seed):
    """Chapa ondulada: ondas a lo largo de u (`ridges` por metro), óxido en vetas, rayones y fila de remaches."""
    u, v = uv_grid(res)
    prof = 0.5 + 0.5 * np.sin(2 * math.pi * ridges * u)
    streak = fbm(res, 3, 40, seed + 1)
    rust = np.clip((fbm(res, 6, 6, seed + 2) - 0.55) * 3.0, 0, 1) * (0.4 + 0.6 * streak)
    scratch = np.clip(vnoise(res, res, 90, 3, seed + 3) - 0.8, 0, 1) * 4
    col = np.array(base)[None, None, :] * (0.78 + 0.35 * prof + 0.18 * (streak - 0.5))[..., None]
    col = col * (1 - rust[..., None] * 0.8) + np.array([0.42, 0.2, 0.09])[None, None, :] * (rust[..., None] * 0.8)
    col += scratch[..., None] * 0.08
    rivet = np.zeros_like(u)
    for k in range(ridges):
        cu = (k + 0.5) / ridges
        for cv in (0.04, 0.96):
            d = ((((u - cu + 0.5) % 1.0) - 0.5) / 0.006) ** 2 + ((((v - cv + 0.5) % 1.0) - 0.5) / 0.006) ** 2
            rivet += np.exp(-d)
    seam = 1 - sstep(0.0, 0.01, np.minimum(v, 1 - v))
    col *= (1 - 0.35 * seam)[..., None]
    col += 0.1 * np.clip(rivet, 0, 1)[..., None]
    hm = prof * 0.6 + 0.04 * streak + 0.12 * np.clip(rivet, 0, 1) - 0.2 * rust
    return col, hm


def tex_solar(res, base=(0.035, 0.07, 0.24), cells=8):
    """Celdas solares monocristalinas: rejilla plateada, busbars y variación por celda. Cubre 1 m con `cells` celdas."""
    rng = np.random.default_rng(5)
    u, v = uv_grid(res)
    ci = np.floor(u * cells).astype(int)
    cj = np.floor(v * cells).astype(int)
    fu = u * cells - ci
    fv = v * cells - cj
    var = 0.8 + rng.random((cells, cells)) * 0.5
    sheen = 0.6 + 0.4 * fbm(res, 6, 6, 5)
    col = np.array(base)[None, None, :] * (var[cj, ci] * sheen)[..., None]
    col += np.array([0.0, 0.02, 0.07])[None, None, :] * (fu * fv)[..., None]
    line = np.minimum(np.minimum(fu, 1 - fu), np.minimum(fv, 1 - fv))
    grid = 1 - sstep(0.012, 0.03, line)
    bus = np.zeros_like(u)
    for k in (1 / 3, 2 / 3):
        bus = np.maximum(bus, 1 - sstep(0.004, 0.012, np.abs(fu - k)))
    fingers = (0.5 + 0.5 * np.sin(fv * 60 * math.pi)) * 0.05
    silver = np.array([0.62, 0.66, 0.7])[None, None, :]
    col = col + fingers[..., None] * np.array([0.1, 0.12, 0.2])[None, None, :]
    col = col * (1 - np.maximum(grid, bus * 0.7)[..., None]) + silver * np.maximum(grid, bus * 0.7)[..., None]
    corner = (np.abs(fu - 0.5) + np.abs(fv - 0.5)) > 0.93
    col = np.where(corner[..., None], silver * 0.9, col)
    return col, grid * 0.3 + bus * 0.1


def tex_hex_metal(res, seed=3):
    """Chapa de acero con relieve de rombos (lozenges) alternados, óxido y tornillos de esquina."""
    rng = np.random.default_rng(seed)
    u, v = uv_grid(res)
    n = 12
    ci = np.floor(u * n).astype(int)
    cj = np.floor(v * n).astype(int)
    fu = u * n - ci - 0.5
    fv = v * n - cj - 0.5
    flip = (ci + cj) % 2 == 0
    a = np.where(flip, fu, fv)
    b = np.where(flip, fv, fu)
    loz = np.clip(1 - (np.abs(a) / 0.42 + np.abs(b) / 0.14), 0, 1)
    loz = sstep(0.0, 0.5, loz)
    dirt = fbm(res, 8, 8, seed + 1)
    rust = np.clip((fbm(res, 5, 5, seed + 2) - 0.62) * 2.0, 0, 1)
    col = np.array([0.52, 0.55, 0.58])[None, None, :] * (0.8 + 0.35 * loz + 0.25 * (dirt - 0.5))[..., None]
    col = col * (1 - rust[..., None] * 0.7) + np.array([0.4, 0.19, 0.1])[None, None, :] * (rust[..., None] * 0.7)
    return col, loz * 0.7 + 0.1 * dirt


def tex_concrete(res, seed=21):
    d = fbm(res, 10, 10, seed, 4)
    s = vnoise(res, res, 120, 120, seed + 5)
    g = 0.42 + 0.25 * (d - 0.5) + 0.08 * (s - 0.5)
    col = np.dstack([g * 1.0, g * 0.99, g * 0.96])
    return col, d * 0.5 + 0.3 * s


def to_image(name, rgb, linear=False):
    h, w = rgb.shape[:2]
    rgba = np.dstack([np.clip(rgb, 0, 1), np.ones((h, w))]).astype(np.float32)
    img = bpy.data.images.new(name, w, h, alpha=False)
    if linear:  # el espacio de color se fija ANTES de escribir píxeles (cambiarlo después vacía el búfer generado)
        img.colorspace_settings.name = "Non-Color"
    img.pixels.foreach_set(rgba.ravel())
    img.pack()
    if TEXDUMP:
        os.makedirs(TEXDUMP, exist_ok=True)
        img.filepath_raw = os.path.join(TEXDUMP, name + ".png")
        img.file_format = "PNG"
        img.save()
    return img


# --------------------------------------------------------------------------------------------------------------
# Materiales (Principled BSDF + Image Texture)
# --------------------------------------------------------------------------------------------------------------

class Mats:
    def __init__(self):
        self.cache = {}
        self.imgs = {}

    def image(self, key, fn, linear=False):
        if key not in self.imgs:
            self.imgs[key] = to_image(key, fn(), linear)
        return self.imgs[key]

    def make(self, name, color=None, normal=None, nstr=1.0, rough=0.8, metal=0.0, base=(0.5, 0.5, 0.5, 1.0)):
        m = bpy.data.materials.new(name)
        m.use_nodes = True
        nt = m.node_tree
        bsdf = nt.nodes["Principled BSDF"]
        bsdf.inputs["Roughness"].default_value = rough
        bsdf.inputs["Metallic"].default_value = metal
        if color is not None:
            t = nt.nodes.new("ShaderNodeTexImage")
            t.image = color
            nt.links.new(t.outputs["Color"], bsdf.inputs["Base Color"])
        else:
            bsdf.inputs["Base Color"].default_value = base
        if normal is not None:
            t2 = nt.nodes.new("ShaderNodeTexImage")
            t2.image = normal
            nm = nt.nodes.new("ShaderNodeNormalMap")
            nm.inputs["Strength"].default_value = nstr
            nt.links.new(t2.outputs["Color"], nm.inputs["Color"])
            nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
        m.use_backface_culling = False
        self.cache[name] = m
        return m

    def get(self, name):
        if name in self.cache:
            return self.cache[name]
        R = 512
        wood_n = lambda: self.image("normal_madera", lambda: height_to_normal(tex_wood(R, 5, (0.3, 0.2, 0.12), 1)[1], 5.0), True)
        spec = {
            "M_Madera_Muro_Oscura": lambda: self.make(name, self.image("col_madera_oscura", lambda: tex_wood(R, 5, (0.23, 0.165, 0.11), 1)[0]), wood_n(), 1.0, 0.88),
            "M_Madera_Vigas_Ocre": lambda: self.make(name, self.image("col_madera_ocre", lambda: tex_wood(R, 5, (0.46, 0.34, 0.18), 7)[0]), wood_n(), 1.0, 0.8),
            "M_Madera_Muro_Media": lambda: self.make(name, self.image("col_madera_media", lambda: tex_wood(R, 5, (0.36, 0.27, 0.18), 3)[0]), wood_n(), 1.0, 0.85),
            "M_Tablones_Techo_Claros": lambda: self.make(name, self.image("col_tablon_claro", lambda: tex_wood(R, 4, (0.6, 0.49, 0.35), 11, 0.1, 0.25)[0]),
                                                         self.image("normal_madera4", lambda: height_to_normal(tex_wood(R, 4, (0.3, 0.2, 0.12), 11, 0.14, 0.25)[1], 5.0), True), 1.0, 0.8),
            "M_Madera_Pintada_Crema": lambda: self.make(name, self.image("col_madera_pintada", lambda: tex_wood(R, 5, (0.52, 0.5, 0.44), 13, 0.06, 0.3)[0]), wood_n(), 0.7, 0.85),
            "M_Tablon_Muelle": lambda: self.make(name, self.image("col_tablon_muelle", lambda: tex_wood(256, 3, (0.42, 0.32, 0.22), 17, 0.2, 0.5)[0]),
                                                  self.image("normal_tablon", lambda: height_to_normal(tex_wood(256, 3, (0.3, 0.2, 0.12), 17, 0.2, 0.5)[1], 3.0), True), 1.0, 0.9),
            "M_Tejado_Pizarra": lambda: self.make(name, self.image("col_pizarra", lambda: tex_tiles(R, (0.19, 0.19, 0.2), 31)[0]),
                                                  self.image("normal_pizarra", lambda: height_to_normal(tex_tiles(R, (0.19, 0.19, 0.2), 31)[1], 6.0), True), 1.0, 0.75),
            "M_Tejado_Teja_Roja": lambda: self.make(name, self.image("col_teja_roja", lambda: tex_tiles(R, (0.5, 0.2, 0.14), 41, 6, 4)[0]),
                                                    self.image("normal_teja_roja", lambda: height_to_normal(tex_tiles(R, (0.5, 0.2, 0.14), 41, 6, 4)[1], 6.0), True), 1.0, 0.7),
            "M_Chapa_Ondulada_Verde": lambda: self.make(name, self.image("col_chapa_verde", lambda: tex_corrugated(R, 6, (0.13, 0.36, 0.2), 51)[0]),
                                                        self.image("normal_chapa_ondulada", lambda: height_to_normal(tex_corrugated(R, 6, (0.13, 0.36, 0.2), 51)[1], 9.0), True), 1.0, 0.45, 0.55),
            "M_Panel_Solar_Celdas": lambda: self.make(name, self.image("col_solar", lambda: tex_solar(R)[0]), None, 1.0, 0.18, 0.2),
            "M_Metal_Hexagonal": lambda: self.make(name, self.image("col_metal_hex", lambda: tex_hex_metal(R)[0]),
                                                   self.image("normal_metal_hex", lambda: height_to_normal(tex_hex_metal(R)[1], 8.0), True), 1.0, 0.45, 0.3),
            "M_Hormigon": lambda: self.make(name, self.image("col_hormigon", lambda: tex_concrete(256)[0]),
                                            self.image("normal_hormigon", lambda: height_to_normal(tex_concrete(256)[1], 3.0), True), 0.6, 0.95),
            "M_Aluminio_Marco": lambda: self.make(name, None, None, rough=0.35, metal=0.9, base=(0.62, 0.64, 0.67, 1)),
            "M_Metal_Oscuro": lambda: self.make(name, None, None, rough=0.55, metal=0.35, base=(0.12, 0.12, 0.13, 1)),
            "M_Vidrio_Oscuro": lambda: self.make(name, None, None, rough=0.08, metal=0.0, base=(0.04, 0.07, 0.1, 1)),
        }
        return spec[name]()


# --------------------------------------------------------------------------------------------------------------
# Constructor de casas: una malla (bmesh) por material
# --------------------------------------------------------------------------------------------------------------

I4 = Matrix.Identity(4)


def rot_y(deg):
    return Matrix.Rotation(math.radians(deg), 4, "Y")


def M_motor(pos=(0, 0, 0), yaw=0.0):
    """Marco local en espacio motor: traslación + giro `yaw` grados alrededor de Y (eje de la pared)."""
    c, s = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    return (Vector(pos), (c, s))


class House:
    def __init__(self, name):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        self.name = name
        self.mats = Mats()
        self.bms = {}
        self.cols = []

    # ---- utilidades de espacio: los marcos son (origen, yaw) y se aplican en espacio motor ----
    @staticmethod
    def frame(p, f):
        o, (c, s) = f
        return Vector((o.x + c * p[0] + s * p[2], o.y + p[1], o.z - s * p[0] + c * p[2]))

    @staticmethod
    def dframe(d, f):
        o, (c, s) = f
        return Vector((c * d[0] + s * d[2], d[1], -s * d[0] + c * d[2]))

    def bm(self, mat):
        if mat not in self.bms:
            self.bms[mat] = bmesh.new()
            self.bms[mat].loops.layers.uv.verify()
        return self.bms[mat]

    # ---- UV: proyección por cara en metros ----
    def uvs(self, bm, faces, tile=1.0, swap=False, align=False, off=(0.0, 0.0)):
        # las UV se calculan con la posición en espacio MOTOR (y arriba): invertimos B()
        layer = bm.loops.layers.uv.verify()
        for f in faces:
            f.normal_update()
            n = Vector((f.normal.x, f.normal.z, -f.normal.y))  # Blender -> motor
            if abs(n.y) > 0.9:
                t, b = Vector((1, 0, 0)), Vector((0, 0, 1))
            else:
                up = Vector((0, 1, 0))
                b = (up - n * up.dot(n)).normalized()
                t = b.cross(n).normalized()
            pts = []
            for lp in f.loops:
                co = lp.vert.co
                p = Vector((co.x, co.z, -co.y))
                u, v = p.dot(t) / tile, p.dot(b) / tile
                if swap:
                    u, v = v, u
                pts.append((lp, u, v))
            if align:
                mu, mv = min(p[1] for p in pts), min(p[2] for p in pts)
            else:
                mu = mv = 0.0
            for lp, u, v in pts:
                lp[layer].uv = (u - mu + off[0], v - mv + off[1])

    # ---- primitivas (todo en espacio motor; se convierte con B()) ----
    def box(self, mat, center, size, rot=(0, 0, 0), bevel=0.012, f=None, tile=1.0, swap=False, align=False, smooth=False):
        """Caja centrada en `center` (x,y,z motor) de dimensiones `size`, con giro `rot` (rad, XYZ motor) y chaflán."""
        f = f or (Vector((0, 0, 0)), (1.0, 0.0))
        bm = self.bm(mat)
        before = set(bm.faces)
        res = bmesh.ops.create_cube(bm, size=1.0)
        verts = res["verts"]
        S = Matrix.Diagonal((size[0], size[1], size[2], 1))
        R = Euler((rot[0], rot[1], rot[2]), "XYZ").to_matrix().to_4x4()
        for vtx in verts:
            p = (S @ Vector((vtx.co.x, vtx.co.y, vtx.co.z, 1))).to_3d()
            p = (R @ p.to_4d()).to_3d()
            p = self.frame((p.x + center[0], p.y + center[1], p.z + center[2]), f)
            vtx.co = B(p)
        bv = min(bevel, 0.3 * min(size))
        if bv > 0.002:
            edges = list({e for vtx in verts for e in vtx.link_edges})
            bmesh.ops.bevel(bm, geom=edges, offset=bv, offset_type="OFFSET", segments=1, affect="EDGES")
        bmesh.ops.recalc_face_normals(bm, faces=[x for x in bm.faces if x not in before])
        new = [x for x in bm.faces if x not in before]
        self.uvs(bm, new, tile, swap, align)
        if smooth:
            for x in new:
                x.smooth = True
        return new

    def beam(self, mat, a, b, w, hgt, up=(0, 1, 0), bevel=0.01, tile=1.0, f=None, swap=False):
        """Viga de sección w x hgt entre dos puntos motor a y b (cualquier dirección)."""
        a, b = Vector(a), Vector(b)
        d = b - a
        L = d.length
        z = d.normalized()
        x = Vector(up).cross(z)
        if x.length < 1e-4:
            x = Vector((1, 0, 0))
        x.normalize()
        y = z.cross(x)
        Rm = Matrix(((x.x, y.x, z.x), (x.y, y.y, z.y), (x.z, y.z, z.z)))
        e = Rm.to_euler("XYZ")
        return self.box(mat, (a + b) / 2, (w, hgt, L), (e.x, e.y, e.z), bevel, f, tile, swap)

    def cyl(self, mat, center, r, h, axis="y", segs=14, r2=None, tile=1.0, smooth=True, f=None):
        bm = self.bm(mat)
        before = set(bm.faces)
        res = bmesh.ops.create_cone(bm, cap_ends=True, segments=segs, radius1=r, radius2=r if r2 is None else r2, depth=h)
        # el cono nace con eje Z de Blender (= Y motor); en espacio motor: (x, z_b->y ...). Se construye en motor con eje Y
        for vtx in res["verts"]:
            p = Vector((vtx.co.x, vtx.co.z, vtx.co.y))  # eje del cono -> motor Y
            if axis == "x":
                p = Vector((p.y, p.x, p.z))
            elif axis == "z":
                p = Vector((p.x, p.z, p.y))
            p = self.frame((p.x + center[0], p.y + center[1], p.z + center[2]), f or (Vector((0, 0, 0)), (1.0, 0.0)))
            vtx.co = B(p)
        bmesh.ops.recalc_face_normals(bm, faces=[x for x in bm.faces if x not in before])
        new = [x for x in bm.faces if x not in before]
        self.uvs(bm, new, tile)
        for x in new:
            x.smooth = smooth and len(x.verts) == 4
        return new

    def prism(self, mat, pts, x0, x1, f=None, tile=1.0, swap=False):
        """Prisma con polígono convexo `pts` [(z,y)...] extruido entre x0 y x1 (motor)."""
        f = f or (Vector((0, 0, 0)), (1.0, 0.0))
        bm = self.bm(mat)
        v0 = [bm.verts.new(B(self.frame((x0, y, z), f))) for z, y in pts]
        v1 = [bm.verts.new(B(self.frame((x1, y, z), f))) for z, y in pts]
        faces = [bm.faces.new(v0), bm.faces.new(v1[::-1])]
        for i in range(len(pts)):
            j = (i + 1) % len(pts)
            faces.append(bm.faces.new((v0[i], v0[j], v1[j], v1[i])))
        c = sum((v.co for v in v0 + v1), Vector()) / (2 * len(pts))
        for x in faces:
            x.normal_update()
            if x.normal.dot(x.calc_center_median() - c) < 0:
                x.normal_flip()
        self.uvs(bm, faces, tile, swap)
        return faces

    def arch(self, mat, x0, L, zc, rx, ry, t, n=28, tile=1.0, ribs=False):
        """Semicilindro elíptico (eje X) con espesor t, cerrado. UV: u a lo largo del eje, v = longitud de arco."""
        bm = self.bm(mat)
        layer = bm.loops.layers.uv.verify()
        P = lambda a, b, k, x: B((x, b * math.sin(math.pi * k / n), zc + a * math.cos(math.pi * k / n)))

        def arcs(a, b):
            s = [0.0]
            for k in range(n):
                p, q = P(a, b, k, 0), P(a, b, k + 1, 0)
                s.append(s[-1] + (p - q).length)
            return s

        out = []
        for (a, b, inward) in ((rx, ry, False), (rx - t, ry - t, True)):
            g = [[bm.verts.new(P(a, b, k, x)) for x in (x0, x0 + L)] for k in range(n + 1)]
            s = arcs(a, b)
            for k in range(n):
                fc = bm.faces.new((g[k][0], g[k][1], g[k + 1][1], g[k + 1][0]))
                mid = B((x0 + L / 2, 0.0, zc))
                fc.normal_update()
                outv = fc.calc_center_median() - mid
                if (fc.normal.dot(outv) < 0) != inward:
                    fc.normal_flip()
                fc.smooth = True
                for lp in fc.loops:
                    ki = [kk for kk in (k, k + 1) if lp.vert in g[kk]][0]
                    lp[layer].uv = ((lp.vert.co.x - x0) / tile, s[ki] / tile)
                out.append(fc)
        flats = []
        # bordes (testas) y arranques
        for xx, ex in ((x0, -1.0), (x0 + L, 1.0)):
            for k in range(n):
                q = [bm.verts.new(P(rx, ry, k, xx)), bm.verts.new(P(rx, ry, k + 1, xx)), bm.verts.new(P(rx - t, ry - t, k + 1, xx)), bm.verts.new(P(rx - t, ry - t, k, xx))]
                fc = bm.faces.new(q)
                fc.normal_update()
                if fc.normal.x * ex < 0:
                    fc.normal_flip()
                flats.append(fc)
        for k, ey in ((0, -1.0), (n, -1.0)):
            q = [bm.verts.new(P(rx, ry, k, x0)), bm.verts.new(P(rx, ry, k, x0 + L)), bm.verts.new(P(rx - t, ry - t, k, x0 + L)), bm.verts.new(P(rx - t, ry - t, k, x0))]
            fc = bm.faces.new(q)
            fc.normal_update()
            if fc.normal.z > 0:  # Blender z = arriba: la base mira abajo
                fc.normal_flip()
            flats.append(fc)
        self.uvs(bm, flats, tile)
        return out

    # ---- elementos compuestos ----
    def wall(self, mat, f, length, y0, y1, thick, openings=(), tile=1.0, bevel=0.01):
        """Muro a lo largo de X local con aberturas [(cx, ancho, ybajo, yalto)]; espesor centrado en z local = 0."""
        ops = sorted(openings, key=lambda o: o[0])
        cur = -length / 2

        def seg(xa, xb, ya, yb):
            if xb - xa > 0.01 and yb - ya > 0.01:
                self.box(mat, ((xa + xb) / 2, (ya + yb) / 2, 0), (xb - xa, yb - ya, thick), (0, 0, 0), bevel, f, tile)

        for cx, w, ya, yb in ops:
            xa, xb = cx - w / 2, cx + w / 2
            seg(cur, xa, y0, y1)
            seg(xa, xb, y0, ya)
            seg(xa, xb, yb, y1)
            cur = xb
        seg(cur, length / 2, y0, y1)

    def window(self, f, cx, cy, w, h, thick, frame="M_Madera_Vigas_Ocre", shutters=False):
        fm = frame
        d = thick + 0.07
        for sx in (-1, 1):
            self.box(fm, (cx + sx * (w / 2 + 0.035), cy, 0), (0.07, h + 0.14, d), f=f)
        for sy in (-1, 1):
            self.box(fm, (cx, cy + sy * (h / 2 + 0.035), 0), (w + 0.14, 0.07, d), f=f)
        self.box(fm, (cx, cy - h / 2 - 0.09, thick / 2 + 0.06), (w + 0.34, 0.06, 0.2), f=f)  # alféizar
        self.box("M_Vidrio_Oscuro", (cx, cy, 0), (w, h, 0.03), bevel=0, f=f)
        self.box(fm, (cx, cy, 0.01), (0.04, h, 0.05), f=f)
        self.box(fm, (cx, cy, 0.01), (w, 0.04, 0.05), f=f)
        if shutters:
            for sx in (-1, 1):
                self.box("M_Madera_Muro_Oscura", (cx + sx * (w / 2 + 0.07 + w / 4), cy, thick / 2 + 0.03), (w / 2, h, 0.04), f=f)

    def door(self, f, cx, h, w, thick, leaf="M_Madera_Muro_Oscura", frame="M_Madera_Vigas_Ocre", y0=0.0):
        d = thick + 0.07
        yc = y0 + h / 2
        self.box(leaf, (cx, yc, -thick / 2 + 0.05), (w, h, 0.06), f=f, tile=1.0, swap=True)
        for sx in (-1, 1):
            self.box(frame, (cx + sx * (w / 2 + 0.05), yc + 0.05, 0), (0.1, h + 0.1, d), f=f)
        self.box(frame, (cx, y0 + h + 0.05, 0), (w + 0.2, 0.12, d), f=f)
        # travesaños y diagonal (por fuera de la hoja), manija de hierro
        for yy in (y0 + 0.3, y0 + h - 0.3):
            self.box(frame, (cx, yy, -thick / 2 + 0.09), (w * 0.92, 0.1, 0.03), f=f)
        self.box("M_Metal_Oscuro", (cx + w * 0.36, yc - 0.05, -thick / 2 + 0.12), (0.04, 0.16, 0.04), f=f)

    def col_box(self, name, center, size):
        self.cols.append((name, center, size))

    # ---- salida ----
    def build_objects(self):
        coll = bpy.context.scene.collection
        objs = []
        for mat, bm in self.bms.items():
            bmesh.ops.triangulate(bm, faces=bm.faces[:], quad_method="BEAUTY", ngon_method="BEAUTY")  # tangentes exigen triángulos
            bm.normal_update()
            me = bpy.data.meshes.new(f"{self.name}_{mat[2:]}")
            bm.to_mesh(me)
            bm.free()
            me.materials.append(self.mats.get(mat))
            o = bpy.data.objects.new(f"{self.name}_{mat[2:]}", me)
            coll.objects.link(o)
            objs.append(o)
        for name, c, s in self.cols:
            bm = bmesh.new()
            bmesh.ops.create_cube(bm, size=1.0)
            for vtx in bm.verts:
                vtx.co = B((vtx.co.x * s[0] + c[0], vtx.co.y * s[1] + c[1], vtx.co.z * s[2] + c[2]))
            me = bpy.data.meshes.new(name)
            bm.to_mesh(me)
            bm.free()
            o = bpy.data.objects.new(name, me)
            coll.objects.link(o)
            objs.append(o)
        return objs

    def export(self, path):
        objs = self.build_objects()
        bpy.ops.object.select_all(action="DESELECT")
        for o in objs:
            o.select_set(True)
        bpy.context.view_layer.objects.active = objs[0]
        tri = sum(len(o.data.polygons) for o in objs)
        bpy.ops.export_scene.gltf(
            filepath=path, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
            export_texcoords=True, export_normals=True, export_tangents=True, export_materials="EXPORT",
            export_image_format="AUTO", export_cameras=False, export_lights=False, export_extras=True,
        )
        print(f"[make_houses] {self.name}: {len(objs)} objetos, {tri} polígonos -> {path} ({os.path.getsize(path) // 1024} KB)")


# --------------------------------------------------------------------------------------------------------------
# Casas
# --------------------------------------------------------------------------------------------------------------

F0 = (Vector((0, 0, 0)), (1.0, 0.0))


def gable_roof(h, W, D, H, rise, ov, mat_roof, mat_gable, mat_beam, ridge_mat, thick=0.1, battens=False, bat_mat=None, swap=False):
    """Tejado a dos aguas con cumbrera a lo largo de X: planchas, cumbrera, cabios, tableros de alero y frontones."""
    run = D / 2 + ov
    xl = W / 2 + ov
    th = math.atan2(rise, run)
    L = math.hypot(run, rise)
    for sz in (1, -1):
        a = (0, H, sz * run)
        b = (0, H + rise, 0)
        n = Vector((0, math.cos(th), sz * math.sin(th)))
        mid = ((Vector(a) + Vector(b)) / 2) + n * (thick / 2)
        # plancha: caja con eje largo = pendiente (dirección b-a), ancho X = 2*xl
        ang = math.atan2(-(b[1] - a[1]), (b[2] - a[2]))
        h.box(mat_roof, mid, (2 * xl, thick, L), (ang, 0, 0), 0.012, swap=swap)
        # cabios bajo el alero y tableros de remate de hastiales
        for xx in np.linspace(-xl + 0.15, xl - 0.15, int(2 * xl / 0.75) + 1):
            p0 = Vector(a) + Vector((xx, -0.02, 0)) - n * 0.07 * 0
            h.beam(mat_beam, (xx, H - 0.06, sz * run), (xx, H + rise - 0.1, 0), 0.07, 0.1, up=(0, 1, 0))
        for sx in (-1, 1):
            h.box(mat_beam, (sx * xl, mid.y - 0.0, mid.z), (0.05, 0.2, L), (ang, 0, 0), 0.008)
        if battens:
            # listones transversales sobre las planchas cada ~0.55 m
            for s in np.arange(0.35, L - 0.1, 0.55):
                pt = Vector(a) + (Vector(b) - Vector(a)).normalized() * s + n * (thick + 0.02)
                h.box(bat_mat, pt, (2 * xl + 0.06, 0.04, 0.07), (ang, 0, 0), 0.006)
    # cumbrera
    h.box(ridge_mat, (0, H + rise + 0.05, 0), (2 * xl + 0.1, 0.12, 0.34), (0, 0, 0), 0.02)
    h.box(ridge_mat, (0, H + rise + 0.0, 0), (2 * xl + 0.05, 0.2, 0.12), (0, 0, 0), 0.01)
    # frontones (triángulos de pared)
    def hy(z):
        return H + rise * (1 - abs(z) / run) - 0.015
    for sx in (-1, 1):
        t = 0.12
        c = sx * (W / 2 - t / 2)
        h.prism(mat_gable, [(-D / 2, H - 0.01), (D / 2, H - 0.01), (D / 2, hy(D / 2)), (0, H + rise - 0.015), (-D / 2, hy(-D / 2))], c - t / 2, c + t / 2)
    return th


def cabana_pequena():
    """(a) Cabaña de madera oscura 5 x 4,2 m, h=3 m, tejado de pizarra a dos aguas, puerta y dos ventanas."""
    h = House("CabanaPequena")
    W, D, H, t = 5.0, 4.2, 3.0, 0.14
    y0 = 0.2
    # zócalo de hormigón que baja bajo el nivel del suelo (por si el terreno es irregular)
    h.box("M_Hormigon", (0, -0.15, 0), (W + 0.24, 0.7, D + 0.24), bevel=0.02, tile=1.0)
    h.box("M_Hormigon", (0, 0.08, D / 2 + 0.5), (1.9, 0.24, 0.9), bevel=0.02)  # escalón
    mat = "M_Madera_Muro_Oscura"
    fr = lambda p, yaw: (Vector(p), (math.cos(math.radians(yaw)), math.sin(math.radians(yaw))))
    walls = {
        "front": (fr((0, 0, D / 2 - t / 2), 0), W, [(0, 1.1, y0, 2.3)]),
        "back": (fr((0, 0, -D / 2 + t / 2), 180), W, [(0.9, 0.9, 1.2, 2.1)]),
        "left": (fr((-W / 2 + t / 2, 0, 0), -90), D - 2 * t, [(0.3, 0.9, 1.2, 2.1)]),
        "right": (fr((W / 2 - t / 2, 0, 0), 90), D - 2 * t, [(-0.3, 0.9, 1.2, 2.1)]),
    }
    for k, (f, L, ops) in walls.items():
        h.wall(mat, f, L, y0, H, t, ops)
    # puerta y ventanas
    f, L, ops = walls["front"]
    h.door(f, 0.0, 2.0, 1.0, t, y0=y0 + 0.0)
    h.window(walls["back"][0], 0.9, 1.65, 0.9, 0.9, t)
    h.window(walls["left"][0], 0.3, 1.65, 0.9, 0.9, t, shutters=True)
    h.window(walls["right"][0], -0.3, 1.65, 0.9, 0.9, t, shutters=True)
    # postes de esquina y viga solera (maderas ocre)
    for sx in (-1, 1):
        for sz in (-1, 1):
            h.box("M_Madera_Vigas_Ocre", (sx * (W / 2 - 0.02), (y0 + H) / 2, sz * (D / 2 - 0.02)), (0.2, H - y0 + 0.02, 0.2), bevel=0.015)
    for sz in (-1, 1):
        h.box("M_Madera_Vigas_Ocre", (0, H + 0.04, sz * (D / 2 + 0.01)), (W + 0.12, 0.12, 0.16), bevel=0.012)
    for sx in (-1, 1):
        h.box("M_Madera_Vigas_Ocre", (sx * (W / 2 + 0.01), H + 0.04, 0), (0.16, 0.12, D + 0.12), bevel=0.012)
    gable_roof(h, W, D, H + 0.1, 1.7, 0.4, "M_Tejado_Pizarra", "M_Madera_Muro_Oscura", "M_Madera_Vigas_Ocre", "M_Madera_Vigas_Ocre")
    h.col_box("COL_Cuerpo", (0, 1.7, 0), (W + 0.2, 3.4, D + 0.2))
    return h


def cabana_ancha():
    """(b) Cabaña ancha 8 x 5 m, h=3,2 m, tejado de tablones claros a dos aguas con listones, cobertizo semicircular
    de chapa ondulada verde delante, chimenea metálica."""
    h = House("CabanaAncha")
    W, D, H, t = 8.0, 5.0, 3.2, 0.14
    y0 = 0.2
    h.box("M_Hormigon", (0, -0.15, 0), (W + 0.24, 0.7, D + 0.24), bevel=0.02)
    mat = "M_Madera_Muro_Media"
    fr = lambda p, yaw: (Vector(p), (math.cos(math.radians(yaw)), math.sin(math.radians(yaw))))
    walls = {
        "front": (fr((0, 0, D / 2 - t / 2), 0), W, [(2.0, 1.1, y0, 2.3), (-2.8, 1.0, 1.1, 2.1), (-1.3, 1.0, 1.1, 2.1)]),
        "back": (fr((0, 0, -D / 2 + t / 2), 180), W, [(-2.0, 1.0, 1.1, 2.1), (0.0, 1.0, 1.1, 2.1), (2.0, 1.0, 1.1, 2.1)]),
        "left": (fr((-W / 2 + t / 2, 0, 0), -90), D - 2 * t, [(0.0, 1.0, 1.1, 2.1)]),
        "right": (fr((W / 2 - t / 2, 0, 0), 90), D - 2 * t, [(0.0, 1.0, 1.1, 2.1)]),
    }
    for k, (f, L, ops) in walls.items():
        h.wall(mat, f, L, y0, H, t, ops)
    f = walls["front"][0]
    h.door(f, 2.0, 2.0, 1.0, t, y0=y0)
    h.window(f, -2.8, 1.6, 1.0, 1.0, t)
    h.window(f, -1.3, 1.6, 1.0, 1.0, t)
    for xx in (-2.0, 0.0, 2.0):
        h.window(walls["back"][0], xx, 1.6, 1.0, 1.0, t)
    h.window(walls["left"][0], 0.0, 1.6, 1.0, 1.0, t)
    h.window(walls["right"][0], 0.0, 1.6, 1.0, 1.0, t)
    for sx in (-1, 1):
        for sz in (-1, 1):
            h.box("M_Madera_Vigas_Ocre", (sx * (W / 2 - 0.02), (y0 + H) / 2, sz * (D / 2 - 0.02)), (0.2, H - y0 + 0.02, 0.2), bevel=0.015)
    for sz in (-1, 1):
        h.box("M_Madera_Vigas_Ocre", (0, H + 0.04, sz * (D / 2 + 0.01)), (W + 0.12, 0.12, 0.16), bevel=0.012)
    for sx in (-1, 1):
        h.box("M_Madera_Vigas_Ocre", (sx * (W / 2 + 0.01), H + 0.04, 0), (0.16, 0.12, D + 0.12), bevel=0.012)
    gable_roof(h, W, D, H + 0.1, 0.9, 0.3, "M_Tablones_Techo_Claros", "M_Madera_Muro_Media", "M_Madera_Vigas_Ocre", "M_Madera_Vigas_Ocre",
               thick=0.1, battens=True, bat_mat="M_Madera_Vigas_Ocre", swap=True)
    # cobertizo semicircular (eje X, de x=0 a 5,5) pegado al frente: chapa ondulada + cuadernas
    zc = D / 2 + 1.6 + 0.03
    h.arch("M_Chapa_Ondulada_Verde", 0.0, 5.5, zc, 1.6, 2.3, 0.05, 28, tile=1.0)
    for xx in (0.05, 1.85, 3.65, 5.4):
        h.arch("M_Metal_Oscuro", xx - 0.06, 0.12, zc, 1.64, 2.34, 0.12, 20)
    # testero cerrado en el extremo +X (tablones) y suelo de hormigón bajo el cobertizo
    pts = [(zc + 1.58 * math.cos(math.pi * k / 20), 2.28 * math.sin(math.pi * k / 20)) for k in range(21)]
    h.prism("M_Madera_Muro_Media", pts[::-1], 5.42, 5.5)
    h.box("M_Hormigon", (2.75, -0.1, zc), (5.6, 0.34, 3.3), bevel=0.02)
    # chimenea metálica
    h.cyl("M_Metal_Oscuro", (3.2, H + 0.9 + 0.7, -0.6), 0.14, 2.3, "y", 14)
    h.cyl("M_Metal_Oscuro", (3.2, H + 0.9 + 0.65, -0.6), 0.2, 0.18, "y", 14)
    h.cyl("M_Metal_Oscuro", (3.2, H + 0.9 + 1.9, -0.6), 0.22, 0.12, "y", 14, r2=0.06)
    h.col_box("COL_Cuerpo", (0, 1.9, 0), (W + 0.2, 3.8, D + 0.2))
    h.col_box("COL_Cobertizo", (2.75, 1.2, zc), (5.5, 2.4, 3.2))
    return h


def caseta_solar():
    """(c) Caseta 3,4 x 3,4 m, h=2,6 m, paredes de tablón pintado, tejado rojizo plano con alero y panel solar inclinado."""
    h = House("CasetaSolar")
    W = D = 3.4
    H, t, y0 = 2.6, 0.12, 0.15
    h.box("M_Hormigon", (0, -0.15, 0), (W + 0.2, 0.7, D + 0.2), bevel=0.02)
    h.box("M_Hormigon", (0, 0.06, D / 2 + 0.45), (1.6, 0.2, 0.8), bevel=0.02)
    mat = "M_Madera_Pintada_Crema"
    fr = lambda p, yaw: (Vector(p), (math.cos(math.radians(yaw)), math.sin(math.radians(yaw))))
    walls = {
        "front": (fr((0, 0, D / 2 - t / 2), 0), W, [(0.0, 1.1, y0, 2.15)]),
        "back": (fr((0, 0, -D / 2 + t / 2), 180), W, []),
        "left": (fr((-W / 2 + t / 2, 0, 0), -90), D - 2 * t, [(0.2, 0.8, 1.1, 1.9)]),
        "right": (fr((W / 2 - t / 2, 0, 0), 90), D - 2 * t, []),
    }
    for k, (f, L, ops) in walls.items():
        h.wall(mat, f, L, y0, H, t, ops)
    h.door(walls["front"][0], 0.0, 2.0, 1.0, t, y0=y0)
    h.window(walls["left"][0], 0.2, 1.5, 0.8, 0.8, t, shutters=True)
    for sx in (-1, 1):
        for sz in (-1, 1):
            h.box("M_Madera_Vigas_Ocre", (sx * (W / 2 - 0.02), (y0 + H) / 2, sz * (D / 2 - 0.02)), (0.18, H - y0, 0.18), bevel=0.012)
    # tejado plano rojizo con alero (losa + cantos) y caballetes
    ov = 0.2
    h.box("M_Tejado_Teja_Roja", (0, H + 0.125, 0), (W + 2 * ov, 0.25, D + 2 * ov), bevel=0.02)
    for sz in (-1, 1):
        h.box("M_Madera_Vigas_Ocre", (0, H + 0.2, sz * (D / 2 + ov)), (W + 2 * ov + 0.06, 0.18, 0.06), bevel=0.01)
    for sx in (-1, 1):
        h.box("M_Madera_Vigas_Ocre", (sx * (W / 2 + ov), H + 0.2, 0), (0.06, 0.18, D + 2 * ov), bevel=0.01)
    # panel solar: 2,6 x 2,0 m, inclinado 25 grados hacia el frente (+Z), sobre dos carriles y patas
    tilt = math.radians(25)
    pw, pl = 2.6, 2.0
    zc, yc = 0.1, H + 0.25 + 0.12 + (2.0 / 2) * math.sin(math.radians(25))
    d = Vector((0, math.sin(tilt), -math.cos(tilt)))  # dirección ascendente de la pendiente (hacia atrás)
    lo = Vector((0, yc, zc)) - d * (pl / 2)
    hi = Vector((0, yc, zc)) + d * (pl / 2)
    ang = math.atan2(-(hi.y - lo.y), (hi.z - lo.z))
    n = Vector((0, math.cos(tilt), math.sin(tilt)))
    ctr = Vector((0, yc, zc)) + n * 0.045
    # marco de aluminio (4 perfiles) y celdas
    h.box("M_Aluminio_Marco", ctr + n * 0.0, (pw, 0.05, pl), (ang, 0, 0), 0.006)
    h.box("M_Panel_Solar_Celdas", ctr + n * 0.03, (pw - 0.12, 0.012, pl - 0.12), (ang, 0, 0), 0.0, tile=1.2, align=True)
    for sx in (-1, 1):
        h.box("M_Aluminio_Marco", ctr + Vector((sx * (pw / 2 - 0.02), 0, 0)) + n * 0.03, (0.05, 0.05, pl), (ang, 0, 0), 0.005)
    for sy in (-1, 1):
        h.box("M_Aluminio_Marco", ctr + d * (sy * (pl / 2 - 0.02)) + n * 0.03, (pw, 0.05, 0.05), (ang, 0, 0), 0.005)
    # carriles y patas bajo el panel
    for sx in (-0.9, 0.9):
        h.beam("M_Metal_Oscuro", lo + Vector((sx, 0, 0)) + n * 0.0 - Vector((0, 0.04, 0)), hi + Vector((sx, 0, 0)) - Vector((0, 0.04, 0)), 0.06, 0.06)
        for s_ in (lo, hi):
            gy = H + 0.25
            h.box("M_Metal_Oscuro", (sx, (gy + s_.y - 0.04) / 2, s_.z), (0.06, s_.y - 0.04 - gy, 0.06), bevel=0.005)
    # caja de baterías/regulador en el muro lateral y conducto
    h.box("M_Metal_Oscuro", (W / 2 + 0.09, 1.2, -0.7), (0.18, 0.5, 0.36), bevel=0.012)
    h.cyl("M_Metal_Oscuro", (W / 2 + 0.05, (H + 0.1 + 1.45) / 2, -0.7), 0.025, H + 0.1 - 1.45 + 0.1, "y", 8)
    h.col_box("COL_Cuerpo", (0, 1.4, 0), (W + 0.2, 2.8, D + 0.2))
    return h


def losa_hex():
    """(d) Losa hexagonal metálica (R=2,5 m; 5 m de punta a punta a lo largo de X), 12 cm de grosor, tornillos."""
    h = House("LosaHexagonal")
    R = 2.5
    h.cyl("M_Metal_Oscuro", (0, -0.0, 0), R, 0.2, "y", 6, smooth=False)  # canto/reborde (de -0.1 a 0.1)
    h.cyl("M_Metal_Hexagonal", (0, 0.045, 0), R * 0.92, 0.15, "y", 6, smooth=False, tile=0.6)
    # tornillos
    for k in range(6):
        a = math.radians(60 * k)
        h.cyl("M_Metal_Oscuro", (R * 0.8 * math.cos(a), 0.14, R * 0.8 * math.sin(a)), 0.06, 0.04, "y", 6, smooth=False)
    h.col_box("COL_Losa", (0, 0.0, 0), (5.0, 0.24, 4.33))
    return h


def tablon():
    """(d) Tablón de embarcadero 0,9 x 0,1 x 2,3 m (veta a lo largo de Z), base en y=0."""
    h = House("Tablon")
    h.box("M_Tablon_Muelle", (0, 0.05, 0), (0.9, 0.1, 2.3), bevel=0.012, swap=True, tile=1.0)
    for sz in (-0.9, 0.9):
        for sx in (-0.3, 0.3):
            h.cyl("M_Metal_Oscuro", (sx, 0.102, sz), 0.022, 0.012, "y", 8)
    h.col_box("COL_Tablon", (0, 0.05, 0), (0.9, 0.1, 2.3))
    return h


BUILDERS = {"cabana_pequena": cabana_pequena, "cabana_ancha": cabana_ancha, "caseta_solar": caseta_solar, "losa_hex": losa_hex, "tablon": tablon}

if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for name, fn in BUILDERS.items():
        if ONLY and name not in ONLY:
            continue
        fn().export(os.path.join(OUT, name + ".glb"))
