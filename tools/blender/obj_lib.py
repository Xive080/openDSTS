"""Biblioteca comun para obj_bano.py, obj_losa.py, obj_vallas.py, obj_jardineras.py, obj_huerto.py.
Coordenadas del motor (X, Y arriba, Z sur); B() -> Blender. Texturas PBR procedurales (numpy, FFT) 2048 px: albedo, normal, ORM.
Camara de la foto: ver photo_ref.py (captura N: objetivo (0,0,-18.8))."""
import math
import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import photo_ref as PR  # noqa: E402

ARGS = dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)
OUT = ARGS.get("out", "/home/deck/DSTS-textures/maps/obj")
TEXN = int(ARGS.get("texn", 2048))
TMP = "/home/deck/.claude/jobs/05277c64/tmp/mine"
ZN = PR.ZN
os.makedirs(OUT, exist_ok=True)


def B(v):
    return Vector((float(v[0]), -float(v[2]), float(v[1])))


def cam_target():
    return (0.0, 0.0, ZN)


def gnd(px, py, plane=0.0):
    """Pixel de la captura N -> punto (x, plane, z)."""
    return PR.unproject(float(px), float(py), cam_target(), plane_y=plane)


def solve_height(base, py):
    """Altura sobre `base` (suelo) a la que el punto proyecta en la fila py."""
    lo, hi = 0.0, 8.0
    for _ in range(40):
        mid = (lo + hi) / 2
        (p, _) = PR.project(np.asarray(base) + np.array([0, mid, 0]), cam_target())
        if p[1] > py:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


# ----------------------------------------------------------------------------------------------------------------
# Ruido y texturas (todo tileable, arrays (n,n) con v hacia arriba)
# ----------------------------------------------------------------------------------------------------------------
def fnoise(n, beta, seed):
    """Ruido tileable de amplitud 1/f^beta, media 0, desviacion 1."""
    rng = np.random.default_rng(seed)
    f = np.fft.fftfreq(n)
    fx, fy = np.meshgrid(f, f)
    r = np.sqrt(fx * fx + fy * fy)
    r[0, 0] = 1
    spec = (rng.normal(size=(n, n)) + 1j * rng.normal(size=(n, n))) / r ** beta
    spec[0, 0] = 0
    a = np.fft.ifft2(spec).real
    return (a / a.std()).astype(np.float32)


def sstep(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def speckle(n, seed, density, rad=1):
    rng = np.random.default_rng(seed)
    m = (rng.random((n, n)) < density).astype(np.float32)
    for _ in range(rad):
        m = np.maximum(m, np.maximum(np.roll(m, 1, 0), np.roll(m, 1, 1)) * 0.7)
    return m


def blur(a, k):
    n = a.shape[0]
    f = np.fft.fftfreq(n)
    fx, fy = np.meshgrid(f, f)
    g = np.exp(-2 * (np.pi * k) ** 2 * (fx * fx + fy * fy))
    return np.fft.ifft2(np.fft.fft2(a) * g).real.astype(np.float32)


def rgb(r, g, b):
    return np.array([r, g, b], np.float32) / 255.0


def mix(a, b, t):
    return a * (1 - t[..., None]) + b * t[..., None]


def height_to_normal(h, strength):
    """h (n,n) v hacia arriba. strength = pendiente por unidad de h."""
    dhdu = (np.roll(h, -1, 1) - np.roll(h, 1, 1)) * 0.5 * strength
    dhdv = (np.roll(h, -1, 0) - np.roll(h, 1, 0)) * 0.5 * strength
    n = np.stack([-dhdu, -dhdv, np.ones_like(h)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return (n * 0.5 + 0.5).astype(np.float32)


def new_img(name, arr, srgb):
    h, w = arr.shape[:2]
    a = np.concatenate([np.clip(arr, 0, 1), np.ones((h, w, 1), np.float32)], -1) if arr.shape[2] == 3 else arr
    im = bpy.data.images.new(name, w, h, alpha=True)
    im.colorspace_settings.name = "sRGB" if srgb else "Non-Color"
    im.pixels.foreach_set(np.ascontiguousarray(a, np.float32).ravel())
    im.pack()
    return im


def dump(name, albedo):
    d = os.environ.get("TEX_DUMP", TMP + "/tex")
    os.makedirs(d, exist_ok=True)
    im = bpy.data.images.new("dump_" + name, albedo.shape[1], albedo.shape[0], alpha=True)
    im.colorspace_settings.name = "sRGB"
    a = np.concatenate([np.clip(albedo, 0, 1), np.ones(albedo.shape[:2] + (1,), np.float32)], -1)
    im.pixels.foreach_set(a.astype(np.float32).ravel())
    im.filepath_raw = os.path.join(d, name + ".png")
    im.file_format = "PNG"
    im.save()
    bpy.data.images.remove(im)


def pool(a, k):
    if k <= 1:
        return a
    h, w = a.shape[:2]
    return a.reshape(h // k, k, w // k, k, *a.shape[2:]).mean((1, 3))


def pbr(name, albedo, rough, metal=0.0, height=None, nstrength=2.0, ao=None, alb_res=None, nrm_res=1024, orm_res=256):
    """Principled con albedo (sRGB, alb_res px), ORM (R=ao, G=rugosidad, B=metal; orm_res px) y normal (nrm_res px, si hay height).
    Las texturas ORM/normal van a menor resolucion para que el GLB no pese cientos de MB (el detalle nitido vive en el albedo y la normal)."""
    n = albedo.shape[0]
    alb = np.clip(albedo, 0, 1).astype(np.float32)
    if ao is not None:
        alb = alb * ao[..., None]
    alb = pool(alb, n // (alb_res or n))
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = new_img(name + "_albedo", alb, True)
    nt.links.new(t.outputs["Color"], bsdf.inputs["Base Color"])
    if os.environ.get("DUMP_TEX", "1") == "1":
        dump(name, alb)
    r = np.broadcast_to(np.asarray(rough, np.float32), (n, n))
    mt = np.broadcast_to(np.asarray(metal, np.float32), (n, n))
    o = np.ones((n, n), np.float32) if ao is None else ao
    orm = pool(np.stack([o, r, mt], -1).astype(np.float32), n // min(orm_res, n))
    t2 = nt.nodes.new("ShaderNodeTexImage")
    t2.image = new_img(name + "_orm", orm, False)
    sp = nt.nodes.new("ShaderNodeSeparateColor")
    nt.links.new(t2.outputs["Color"], sp.inputs["Color"])
    nt.links.new(sp.outputs["Green"], bsdf.inputs["Roughness"])
    nt.links.new(sp.outputs["Blue"], bsdf.inputs["Metallic"])
    if height is not None:
        nm_img = height_to_normal(height, nstrength)
        nm_img = pool(nm_img, n // min(nrm_res, n))
        nm_img = nm_img / np.linalg.norm(nm_img * 2 - 1, axis=-1, keepdims=True).clip(1e-3) * 0 + nm_img
        t3 = nt.nodes.new("ShaderNodeTexImage")
        t3.image = new_img(name + "_normal", nm_img.astype(np.float32), False)
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nt.links.new(t3.outputs["Color"], nm.inputs["Color"])
        nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
    m.use_backface_culling = False
    return m


def flat_mat(name, color, rough=0.8, metal=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    m.use_backface_culling = False
    return m


# ----------------------------------------------------------------------------------------------------------------
# Constructor de mallas (bmesh): cajas con bisel, barras, cilindros, elipsoides; UV en metros
# ----------------------------------------------------------------------------------------------------------------
class Bld:
    def __init__(self, name, seed=1):
        self.name = name
        self.bm = bmesh.new()
        self.uv = self.bm.loops.layers.uv.new("UVMap")
        self.mats = []
        self.rng = np.random.default_rng(seed)

    def mat(self, m):
        if m not in self.mats:
            self.mats.append(m)
        return self.mats.index(m)

    def _add(self, bm2, M, c, mi, tile, uvmode="box", uvofs=None, smooth=False):
        """bm2: malla en coordenadas locales (x,y,z del motor). M: matriz 3x3 local->motor (columnas = ejes). c: traslacion."""
        bm = self.bm
        M = np.asarray(M)
        c = np.asarray(c, float)
        ofs = uvofs if uvofs is not None else self.rng.random(2) * 7
        bm2.normal_update()
        vmap = {v: bm.verts.new(B(M @ np.array(v.co[:]) + c)) for v in bm2.verts}
        for f in bm2.faces:
            try:
                nf = bm.faces.new([vmap[v] for v in f.verts])
            except ValueError:
                continue
            nf.material_index = mi
            nf.smooth = smooth
            nr = np.abs(np.array(f.normal[:]))
            ax = int(nr.argmax())
            for ls, ld in zip(f.loops, nf.loops):
                p = np.array(ls.vert.co[:])
                if uvmode == "box":
                    a, b2 = [(p[2], p[1]), (p[0], p[2]), (p[0], p[1])][ax]
                    ld[self.uv].uv = (a / tile + ofs[0], b2 / tile + ofs[1])
                else:
                    ld[self.uv].uv = uvmode(p, np.array(f.normal[:]))
        bm2.free()

    @staticmethod
    def rot(yaw=0.0, tilt=0.0, roll=0.0):
        cy, sy = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
        ct, st = math.cos(math.radians(tilt)), math.sin(math.radians(tilt))
        cr, sr = math.cos(math.radians(roll)), math.sin(math.radians(roll))
        Ry = np.array([[cy, 0, sy], [0, 1, 0], [-sy, 0, cy]])
        Rx = np.array([[1, 0, 0], [0, ct, -st], [0, st, ct]])
        Rz = np.array([[cr, -sr, 0], [sr, cr, 0], [0, 0, 1]])
        return Ry @ Rx @ Rz

    def box(self, c, size, mat, yaw=0.0, tilt=0.0, roll=0.0, bevel=0.01, seg=2, tile=1.0, uvmode="box", uvofs=None, base=True, axes=None):
        """c = centro de la base (base=True) o del volumen. size (w,h,d) en ejes locales x,y,z."""
        w, h, d = size
        bm2 = bmesh.new()
        bmesh.ops.create_cube(bm2, size=1.0)
        for v in bm2.verts:
            v.co = Vector((v.co.x * w, v.co.y * h + (h / 2 if base else 0), v.co.z * d))
        if bevel > 0:
            bmesh.ops.bevel(bm2, geom=list(bm2.edges), offset=min(bevel, min(size) * 0.45), segments=seg, affect="EDGES")
        M = self.rot(yaw, tilt, roll) if axes is None else axes
        self._add(bm2, M, c, self.mat(mat), tile, uvmode, uvofs)

    def beam(self, p0, p1, t1, mat, bevel=0.004, tile=1.0, up=(0, 1, 0), t2=None, seg=1):
        """Barra de seccion t1 (ancho local x) x t2 (alto local y) entre p0 y p1 (motor)."""
        p0, p1 = np.asarray(p0, float), np.asarray(p1, float)
        d = p1 - p0
        L = np.linalg.norm(d)
        zx = d / L
        yx = np.asarray(up, float) - np.dot(up, zx) * zx
        if np.linalg.norm(yx) < 1e-3:
            yx = np.array([1.0, 0, 0]) - zx[0] * zx
        yx /= np.linalg.norm(yx)
        xx = np.cross(yx, zx)
        self.box((p0 + p1) / 2, (t1, t2 or t1, L), mat, bevel=bevel, seg=seg, base=False, tile=tile, axes=np.stack([xx, yx, zx], 1))

    def cyl(self, c, r, h, mat, seg=16, tile=1.0, r2=None, axes=None, smooth=True):
        """Cilindro/cono con eje local Y; c = centro de la base."""
        bm2 = bmesh.new()
        bmesh.ops.create_cone(bm2, cap_ends=True, segments=seg, radius1=r, radius2=r if r2 is None else r2, depth=h)
        for v in bm2.verts:
            v.co = Vector((v.co.x, v.co.z + h / 2, -v.co.y))
        self._add(bm2, np.eye(3) if axes is None else axes, c, self.mat(mat), tile, "box", smooth=smooth)

    def ellipsoid(self, c, size, mat, noise=None, sub=3, yaw=0.0, tile=1.0, flat_base=0.0, axes=None, uvmode="box"):
        """Elipsoide (semiejes size) con deformacion radial opcional noise(p_unit)->factor. Base aplanada: flat_base = fraccion del radio vertical inferior que se corta."""
        bm2 = bmesh.new()
        bmesh.ops.create_icosphere(bm2, subdivisions=sub, radius=1.0)
        for v in bm2.verts:
            p = np.array(v.co[:])
            k = 1.0 if noise is None else noise(p)
            q = p * k * np.asarray(size, float)
            if flat_base and q[1] < -size[1] * (1 - flat_base):
                q[1] = -size[1] * (1 - flat_base)
            v.co = Vector(q)
        self._add(bm2, self.rot(yaw) if axes is None else axes, c, self.mat(mat), tile, uvmode, smooth=True)

    def grid(self, c, size, nx, nz, hfunc, mat, tile=1.0, uvmode=None, axes=None, keep=None):
        """Malla de alturas sobre el plano local XZ (centro c, tamano (w,d)); hfunc(x,z)-> y (en coordenadas locales centradas). UV planar en metros."""
        w, d = size
        xs = np.linspace(-w / 2, w / 2, nx)
        zs = np.linspace(-d / 2, d / 2, nz)
        bm2 = bmesh.new()
        vs = [[bm2.verts.new(Vector((x, float(hfunc(x, z)), z))) for x in xs] for z in zs]
        for j in range(nz - 1):
            for i in range(nx - 1):
                if keep is not None and not (keep(xs[i], zs[j]) or keep(xs[i + 1], zs[j]) or keep(xs[i], zs[j + 1]) or keep(xs[i + 1], zs[j + 1])):
                    continue
                bm2.faces.new((vs[j][i], vs[j][i + 1], vs[j + 1][i + 1], vs[j + 1][i]))
        bmesh.ops.delete(bm2, geom=[v for v in bm2.verts if not v.link_faces], context="VERTS")
        bmesh.ops.recalc_face_normals(bm2, faces=list(bm2.faces))
        for f in bm2.faces:
            if f.normal.y < 0:
                f.normal_flip()
        mi = self.mat(mat)
        M = np.eye(3) if axes is None else axes
        um = uvmode or (lambda p, n: (p[0] / tile, p[2] / tile))
        self._add(bm2, M, c, mi, tile, um, smooth=True)

    def to_object(self, name=None):
        me = bpy.data.meshes.new(name or self.name)
        self.bm.to_mesh(me)
        self.bm.free()
        for m in self.mats:
            me.materials.append(m)
        o = bpy.data.objects.new(name or self.name, me)
        bpy.context.scene.collection.objects.link(o)
        return o


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def export_glb(name, objs):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    path = os.path.join(OUT, name + ".glb")
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=False, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=True, export_materials="EXPORT",
        export_image_format="AUTO", export_cameras=False, export_lights=False, export_extras=True)
    print(f"[obj] {name}.glb -> {path} ({os.path.getsize(path) // 1024} KB)")
    return path


def col_obj(name, c, size, yaw=0.0):
    """Malla de colision COL_* (caja simple, sin material)."""
    b = Bld(name)
    b.box(c, size, flat_mat("col", (1, 1, 1)), yaw=yaw, bevel=0)
    return b.to_object(name)


def quat_y(deg):
    a = math.radians(deg) / 2
    return (0.0, math.sin(a), 0.0, math.cos(a))


def place_block(name, glb, pos, yaw, extra=""):
    q = quat_y(yaw)
    return (f"entity {name} model ../../../../../DSTS-textures/maps/obj/{glb}.glb\n  pos {pos[0]:.3f} {pos[1]:.3f} {pos[2]:.3f}\n"
            f"  rot {q[0]:.5f} {q[1]:.5f} {q[2]:.5f} {q[3]:.5f}\n{extra}")


def write_place(name, text):
    with open(os.path.join(TMP, name + "_place.txt"), "w") as f:
        f.write(text)
    print(text)
