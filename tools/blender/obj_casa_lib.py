"""Utilidades compartidas por obj_casa_beige.py / obj_cobertizo.py (ruido, normal/ORM horneados, mallas bmesh, tubos, exportacion).
Convenciones: se modela en coordenadas del motor (X, Y arriba, Z) y B() pasa a Blender (x,-z,y); el exportador (+Y up) las deshace.
Texturas: arrays (alto, ancho, C) con fila 0 = v 0 (Blender); albedo en sRGB, normal/ORM en Non-Color (ver docs/BLENDER.md)."""
import math
import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import photo_ref as PR  # noqa: E402

REF = "/home/deck/.claude/uploads/05277c64-bdc4-43b0-91e1-95442a9ed3e9/768fc779-image.webp"
CAM_T = PR.TARGET_N        # objetivo de la captura Norte


def B(v):
    return Vector((v[0], -v[2], v[1]))


def args():
    return dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)


# ---------------------------------------------------------------- foto -> mundo
def gnd(px, py, plane=0.0):
    return PR.unproject(float(px), float(py), CAM_T, plane_y=plane)


def solve_h(base, py):
    lo, hi = 0.0, 8.0
    for _ in range(40):
        mid = (lo + hi) / 2
        p, _ = PR.project(base + np.array([0, mid, 0]), CAM_T)
        if p[1] > py:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


def house_frame():
    """Caja de la casa beige medida en la foto (mismas esquinas que make_map.MEASURE['casa2'])."""
    fbl, ftl, ftr, btl = (302, 352), (300, 268), (442, 240), (258, 210)
    g = gnd(*fbl)
    h = solve_h(g, ftl[1])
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
    return dict(x=float(ctr[0]), z=float(ctr[1]), w=w, d=d, h=float(h), yaw=yaw)


def to_local(F, px, py, plane=0.0):
    """Pixel de la foto -> (lx, lz) en el marco de la casa (X a lo largo del frente, +Z hacia fuera)."""
    p = gnd(px, py, plane)
    s, c = math.sin(math.radians(F["yaw"])), math.cos(math.radians(F["yaw"]))
    dx, dz = p[0] - F["x"], p[2] - F["z"]
    return dx * c - dz * s, dx * s + dz * c


# ---------------------------------------------------------------- ruido
def _grid(rng, cy, cx):
    return rng.random((cy, cx)).astype(np.float32)


def vnoise(h, w, cy, cx, rng):
    """Ruido de valor periodico, cy x cx celdas, interpolacion suave; devuelve (h,w) en 0..1."""
    g = _grid(rng, cy, cx)
    y = (np.arange(h, dtype=np.float32) + 0.5) / h * cy
    x = (np.arange(w, dtype=np.float32) + 0.5) / w * cx
    y0, x0 = np.floor(y).astype(np.int32), np.floor(x).astype(np.int32)
    fy, fx = y - y0, x - x0
    fy, fx = fy * fy * (3 - 2 * fy), fx * fx * (3 - 2 * fx)
    y1, x1 = (y0 + 1) % cy, (x0 + 1) % cx
    y0, x0 = y0 % cy, x0 % cx
    a = g[y0][:, x0]
    b = g[y0][:, x1]
    c = g[y1][:, x0]
    d = g[y1][:, x1]
    fxr = fx[None, :]
    fyc = fy[:, None]
    return (a * (1 - fxr) + b * fxr) * (1 - fyc) + (c * (1 - fxr) + d * fxr) * fyc


def fbm(h, w, cy, cx, rng, octs=4, pers=0.5):
    out = np.zeros((h, w), np.float32)
    amp, tot = 1.0, 0.0
    for o in range(octs):
        out += amp * vnoise(h, w, max(1, int(cy * 2 ** o)), max(1, int(cx * 2 ** o)), rng)
        tot += amp
        amp *= pers
    return out / tot


def smoothstep(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def blur(a, r):
    if r < 1:
        return a
    k = 2 * r + 1
    pad = np.pad(a, ((r, r), (r, r)) + ((0, 0),) * (a.ndim - 2), mode="wrap" if False else "edge")
    c = np.cumsum(np.cumsum(pad, 0), 1)
    c = np.pad(c, ((1, 0), (1, 0)) + ((0, 0),) * (a.ndim - 2))
    return (c[k:, k:] - c[:-k, k:] - c[k:, :-k] + c[:-k, :-k]) / (k * k)


def grid_xy(h, w, sx, sy):
    """Coordenadas fisicas (metros) por pixel: X en [0,sx], Y en [0,sy] (fila 0 -> Y=0)."""
    X = (np.arange(w, dtype=np.float32) + 0.5) / w * sx
    Y = (np.arange(h, dtype=np.float32) + 0.5) / h * sy
    return np.meshgrid(X, Y)


def seg_dist(X, Y, p0, p1):
    vx, vy = p1[0] - p0[0], p1[1] - p0[1]
    t = np.clip(((X - p0[0]) * vx + (Y - p0[1]) * vy) / (vx * vx + vy * vy + 1e-12), 0, 1)
    return np.hypot(X - (p0[0] + t * vx), Y - (p0[1] + t * vy))


def poly_dist(X, Y, pts):
    d = None
    for a, b in zip(pts[:-1], pts[1:]):
        s = seg_dist(X, Y, a, b)
        d = s if d is None else np.minimum(d, s)
    return d


def srgb2lin(c):
    c = np.asarray(c, np.float32)
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def lin2srgb(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def rgb(r, g, b):
    return np.array([r, g, b], np.float32) / 255.0


# ---------------------------------------------------------------- PBR horneado
def normal_from_height(hmap, ppm, strength=1.0):
    """Altura en metros (h,w) -> normal tangente OpenGL (+V = fila creciente), ppm = pixeles por metro."""
    gy, gx = np.gradient(hmap)
    gx = gx * ppm * strength
    gy = gy * ppm * strength
    n = np.stack([-gx, -gy, np.ones_like(gx)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return n * 0.5 + 0.5


def cavity(hmap, r=6):
    """Oclusion barata: altura menos su desenfoque (huecos oscurecen)."""
    c = hmap - blur(hmap, r)
    s = np.std(c) + 1e-9
    return np.clip(1.0 + c / s * 0.18, 0.55, 1.0)


def orm(ao, rough, metal):
    return np.stack([ao, rough, metal], -1).astype(np.float32)


def new_img(name, arr, srgb=True):
    h, w = arr.shape[:2]
    a = np.concatenate([np.clip(arr[..., :3], 0, 1), np.ones((h, w, 1), np.float32)], -1) if arr.shape[2] == 3 else arr
    im = bpy.data.images.new(name, w, h, alpha=True)
    im.colorspace_settings.name = "sRGB" if srgb else "Non-Color"   # ANTES de escribir los pixeles
    im.pixels.foreach_set(np.ascontiguousarray(a, np.float32).ravel())
    im.pack()
    return im


def make_mat(name, albedo=None, nrm=None, ormt=None, color=(1, 1, 1, 1), rough=0.9, metal=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = color
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Metallic"].default_value = metal
    if albedo is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = albedo
        nt.links.new(t.outputs["Color"], bsdf.inputs["Base Color"])
    if ormt is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = ormt
        sp = nt.nodes.new("ShaderNodeSeparateColor")
        nt.links.new(t.outputs["Color"], sp.inputs["Color"])
        nt.links.new(sp.outputs["Green"], bsdf.inputs["Roughness"])
        nt.links.new(sp.outputs["Blue"], bsdf.inputs["Metallic"])
        bsdf.inputs["Roughness"].default_value = 1.0
        bsdf.inputs["Metallic"].default_value = 1.0
    if nrm is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = nrm
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nt.links.new(t.outputs["Color"], nm.inputs["Color"])
        nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
    m.use_backface_culling = False
    return m


def pbr_mat(name, alb, hmap, ppm, rough, metal, nstr=1.0, ao=None):
    """alb (h,w,3) sRGB; hmap en metros; rough/metal escalares o mapas."""
    h, w = alb.shape[:2]
    ao = cavity(hmap) if ao is None else ao
    rough = np.broadcast_to(np.asarray(rough, np.float32), (h, w))
    metal = np.broadcast_to(np.asarray(metal, np.float32), (h, w))
    return make_mat(name, new_img(name + "_alb", alb, True),
                    new_img(name + "_nrm", normal_from_height(hmap, ppm, nstr).astype(np.float32), False),
                    new_img(name + "_orm", orm(ao, rough, metal), False))


# ---------------------------------------------------------------- mallas
class Mesh:
    """Constructor bmesh en coordenadas del motor. quad/tri con UV explicitas; materiales por indice."""

    def __init__(self, name):
        self.name, self.bm, self.mats = name, bmesh.new(), []
        self.uv = self.bm.loops.layers.uv.new("UVMap")

    def mat(self, m):
        if m not in self.mats:
            self.mats.append(m)
        return self.mats.index(m)

    def face(self, pts, m, uvs, flip=False, hint=None):
        """hint: direccion (motor) hacia la que debe mirar la normal; si el bobinado sale al reves se invierte."""
        if hint is not None and len(pts) >= 3:
            p0, p1, p2 = (np.asarray(p, float) for p in pts[:3])
            if np.dot(np.cross(p1 - p0, p2 - p0), hint) < 0:
                flip = not flip
        vs = [self.bm.verts.new(B(p)) for p in (pts[::-1] if flip else pts)]
        uu = uvs[::-1] if flip else uvs
        try:
            f = self.bm.faces.new(vs)
        except ValueError:
            return None
        f.material_index = self.mat(m)
        for lp, uv in zip(f.loops, uu):
            lp[self.uv].uv = uv
        return f

    def box(self, c, size, m, rot=0.0, uvscale=1.0, tex_ppm=None, mats=None):
        """Caja centrada en c (x,y,z centro), size (sx,sy,sz); giro rot sobre Y. UV en metros / uvscale. Caras con normal hacia fuera."""
        sx, sy, sz = size
        co, si = math.cos(math.radians(rot)), math.sin(math.radians(rot))

        def P(lx, ly, lz):
            return (c[0] + lx * co + lz * si, c[1] + ly, c[2] - lx * si + lz * co)

        x0, x1, y0, y1, z0, z1 = -sx / 2, sx / 2, -sy / 2, sy / 2, -sz / 2, sz / 2
        F = {
            "front": ([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], (sx, sy)),
            "back": ([(x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)], (sx, sy)),
            "right": ([(x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)], (sz, sy)),
            "left": ([(x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)], (sz, sy)),
            "top": ([(x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)], (sx, sz)),
            "bottom": ([(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)], (sx, sz)),
        }
        for k, (pts, (a, b)) in F.items():
            mm = m if mats is None else mats.get(k, m)
            if mm is None:
                continue
            self.face([P(*p) for p in pts], mm, [(0, 0), (a / uvscale, 0), (a / uvscale, b / uvscale), (0, b / uvscale)])

    def cyl(self, c, r, h, m, n=10, axis="y", caps=True, uvscale=0.1):
        """Cilindro (eje y por defecto; 'x'/'z' para tumbarlo) centrado en c."""
        ring = [(r * math.cos(2 * math.pi * i / n), r * math.sin(2 * math.pi * i / n)) for i in range(n)]

        def P(a, b, t):   # (a,b) en la seccion, t a lo largo del eje
            if axis == "y":
                return (c[0] + a, c[1] + t, c[2] + b)
            if axis == "x":
                return (c[0] + t, c[1] + a, c[2] + b)
            return (c[0] + a, c[1] + b, c[2] + t)

        for i in range(n):
            j = (i + 1) % n
            q = [P(*ring[i], -h / 2), P(*ring[j], -h / 2), P(*ring[j], h / 2), P(*ring[i], h / 2)]
            self.face(q, m, [(i / n, 0), ((i + 1) / n, 0), ((i + 1) / n, h / uvscale), (i / n, h / uvscale)])
        if caps:
            for s_ in (-1, 1):
                pts = [P(*ring[i], s_ * h / 2) for i in range(n)]
                uvs = [(0.5 + ring[i][0] / (2 * r), 0.5 + ring[i][1] / (2 * r)) for i in range(n)]
                self.face(pts, m, uvs, flip=(s_ < 0))

    def tube(self, pts, r, m, sides=8, closed=False, cap=True):
        """Barrido de un circulo por una polilinea (pts en motor)."""
        pts = [np.asarray(p, float) for p in pts]
        n = len(pts)
        rings = []
        prev_n = None
        for i, p in enumerate(pts):
            if closed:
                t = pts[(i + 1) % n] - pts[(i - 1) % n]
            else:
                t = pts[min(i + 1, n - 1)] - pts[max(i - 1, 0)]
            t = t / (np.linalg.norm(t) + 1e-12)
            ref = np.array([0, 1.0, 0]) if abs(t[1]) < 0.9 else np.array([1.0, 0, 0])
            nn = np.cross(t, ref)
            nn /= np.linalg.norm(nn)
            bb = np.cross(t, nn)
            rings.append([p + r * (math.cos(2 * math.pi * k / sides) * nn + math.sin(2 * math.pi * k / sides) * bb) for k in range(sides)])
        L = 0.0
        ls = [0.0]
        for i in range(1, n):
            L += np.linalg.norm(pts[i] - pts[i - 1])
            ls.append(L)
        rng_ = range(n) if closed else range(n - 1)
        for i in rng_:
            j = (i + 1) % n
            for k in range(sides):
                k2 = (k + 1) % sides
                q = [rings[i][k], rings[i][k2], rings[j][k2], rings[j][k]]
                self.face(q, m, [(k / sides, ls[i] / 0.1), ((k + 1) / sides, ls[i] / 0.1), ((k + 1) / sides, ls[j] / 0.1 if j else L / 0.1), (k / sides, ls[j] / 0.1 if j else L / 0.1)], flip=True)
        if cap and not closed:
            for ring, fl in ((rings[0], True), (rings[-1], False)):
                self.face(ring, m, [(0.5, 0.5)] * sides, flip=fl)

    def finish(self, recalc=True):
        bm = self.bm
        if recalc:
            bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
        me = bpy.data.meshes.new(self.name)
        bmesh.ops.triangulate(bm, faces=bm.faces[:])
        bm.to_mesh(me)
        bm.free()
        for m in self.mats:
            me.materials.append(m)
        ob = bpy.data.objects.new(self.name, me)
        bpy.context.scene.collection.objects.link(ob)
        return ob


def smooth_by_angle(ob, deg=40):
    """Normales suaves por angulo (para arcos/tubos manteniendo aristas duras)."""
    me = ob.data
    me.polygons.foreach_set("use_smooth", [True] * len(me.polygons))
    try:
        bpy.context.view_layer.objects.active = ob
        ob.select_set(True)
        bpy.ops.object.shade_auto_smooth(angle=math.radians(deg))
    except Exception:
        pass


def export_glb(objs, path):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    os.makedirs(os.path.dirname(path), exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=True, export_materials="EXPORT",
        export_image_format="AUTO", export_cameras=False, export_lights=False, export_extras=True)
    print(f"[obj] {path} {os.path.getsize(path) // 1024} KB")
