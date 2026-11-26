"""Utilidades de obj_acantilado.py / obj_estanque.py (Blender 5.x headless).
Modelado en coordenadas del MOTOR (X, Y arriba, Z sur); B() -> Blender (x,-z,y); el exportador (+Y up) las deshace.
Texturas: arrays numpy (fila 0 = parte INFERIOR de la imagen, como Blender) -> imagen empaquetada -> Principled BSDF."""
import json
import os
import struct
import sys

import bpy
import numpy as np
from mathutils import Vector


def B(v):
    return Vector((v[0], -v[2], v[1]))


def args():
    return dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)


# ------------------------------------------------------------------ ruido (vectorizado)
def sstep(t):
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3 - 2 * t)


def vnoise(h, w, cy, cx, seed, wrap=False):
    """Ruido de valor suave de (h,w) con cy x cx celdas. float32 0..1."""
    rng = np.random.default_rng(seed)
    g = rng.random((cy + 3, cx + 3)).astype(np.float32)
    if wrap:
        g[-3:, :] = g[:3, :]
        g[:, -3:] = g[:, :3]
    y = np.linspace(0, cy, h, endpoint=False, dtype=np.float32)
    x = np.linspace(0, cx, w, endpoint=False, dtype=np.float32)
    iy, ix = y.astype(np.int32), x.astype(np.int32)
    fy, fx = sstep(y - iy)[:, None], sstep(x - ix)[None, :]
    a = g[iy][:, ix] * (1 - fx) + g[iy][:, ix + 1] * fx
    b = g[iy + 1][:, ix] * (1 - fx) + g[iy + 1][:, ix + 1] * fx
    return a * (1 - fy) + b * fy


def fbm(h, w, sy, sx, seed, octs=4, gain=0.5):
    out = np.zeros((h, w), np.float32)
    amp, tot = 1.0, 0.0
    for o in range(octs):
        out += amp * vnoise(h, w, max(1, int(sy * 2 ** o)), max(1, int(sx * 2 ** o)), seed * 101 + o)
        tot += amp
        amp *= gain
    return out / tot


def voronoi(h, w, cy, cx, seed, ids=False):
    """(F1, F2) en unidades de celda (cy x cx celdas, puntos con jitter)."""
    rng = np.random.default_rng(seed)
    P = rng.random((cy + 2, cx + 2, 2)).astype(np.float32)
    y = np.linspace(0, cy, h, endpoint=False, dtype=np.float32)
    x = np.linspace(0, cx, w, endpoint=False, dtype=np.float32)
    iy, ix = y.astype(np.int32), x.astype(np.int32)
    fy, fx = (y - iy)[:, None], (x - ix)[None, :]
    R = rng.random((cy + 2, cx + 2)).astype(np.float32)
    f1 = np.full((h, w), 9.0, np.float32)
    f2 = np.full((h, w), 9.0, np.float32)
    cid = np.zeros((h, w), np.float32)
    for dy in (-1, 0, 1):
        for dx in (-1, 0, 1):
            jy = (iy + dy) % (cy + 2)
            jx = (ix + dx) % (cx + 2)
            py = P[jy][:, :, 0][:, jx] + dy
            px = P[jy][:, :, 1][:, jx] + dx
            d = np.hypot(py - fy, px - fx)
            m = d < f1
            f2 = np.where(m, f1, np.minimum(f2, d))
            f1 = np.where(m, d, f1)
            if ids:
                cid = np.where(m, R[jy][:, jx], cid)
    return (f1, f2, cid) if ids else (f1, f2)


def blur(a, rad):
    """Caja separable (borde replicado), rad en pixeles."""
    if rad < 1:
        return a
    k = 2 * rad + 1
    out = a
    for ax in (0, 1):
        pad = [(0, 0)] * a.ndim
        pad[ax] = (rad + 1, rad)
        c = np.cumsum(np.pad(out, pad, mode="edge"), ax, dtype=np.float64)
        hi = [slice(None)] * a.ndim
        lo = [slice(None)] * a.ndim
        hi[ax] = slice(k, None)
        lo[ax] = slice(0, -k)
        out = ((c[tuple(hi)] - c[tuple(lo)]) / k).astype(np.float32)
    return out


def blur2(a, rad):
    return blur(blur(a, rad), rad)


def normal_from_height(hm, px_per_m, strength=1.0):
    """Altura (m), filas hacia +v, columnas hacia +u -> normal tangente RGB 0..1 (glTF: +Y = +v)."""
    gy, gx = np.gradient(hm, 1.0 / px_per_m)
    n = np.stack([-gx * strength, -gy * strength, np.ones_like(hm)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return (n * 0.5 + 0.5).astype(np.float32)


# ------------------------------------------------------------------ imagenes y materiales
def new_img(name, arr, srgb=True):
    h, w = arr.shape[:2]
    if arr.shape[2] == 3:
        arr = np.concatenate([arr, np.ones((h, w, 1), np.float32)], -1)
    im = bpy.data.images.new(name, w, h, alpha=True)
    im.colorspace_settings.name = "sRGB" if srgb else "Non-Color"   # ANTES de escribir pixeles (docs/BLENDER.md)
    im.pixels.foreach_set(np.ascontiguousarray(arr, np.float32).ravel())
    im.pack()
    return im


def make_mat(name, base=None, orm=None, nrm=None, alpha=None, color=(1, 1, 1, 1), rough=0.9, metal=0.0, blend=False):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = color
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Metallic"].default_value = metal
    if base is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = base
        nt.links.new(t.outputs["Color"], bsdf.inputs["Base Color"])
        if alpha:
            nt.links.new(t.outputs["Alpha"], bsdf.inputs["Alpha"])
    if orm is not None:
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = orm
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
    if blend:
        m.surface_render_method = "BLENDED"
    return m


def pbr_mat(name, albedo, rough, metal, nrm, **kw):
    """albedo (h,w,3) sRGB; rough/metal (h,w) -> ORM (R=AO, G=rugosidad, B=metal)."""
    h, w = rough.shape
    orm = np.stack([np.ones((h, w), np.float32), rough, metal], -1).astype(np.float32)
    return make_mat(name, base=new_img(name + "_c", albedo), orm=new_img(name + "_orm", orm, False),
                    nrm=new_img(name + "_n", nrm, False), **kw)


# ------------------------------------------------------------------ mallas
def make_mesh(name, verts, faces, mat_idx=None, uv=None, mats=(), smooth=True):
    """verts (N,3) motor; faces (F,3); uv (N,2) por vertice -> bpy mesh."""
    verts = np.asarray(verts, np.float64)
    b = np.stack([verts[:, 0], -verts[:, 2], verts[:, 1]], 1)
    me = bpy.data.meshes.new(name)
    me.from_pydata(b.tolist(), [], np.asarray(faces).tolist())
    for m in mats:
        me.materials.append(m)
    if mat_idx is not None:
        me.polygons.foreach_set("material_index", np.asarray(mat_idx, np.int32))
    if smooth:
        me.shade_smooth()
    if uv is not None:
        uv = np.asarray(uv, np.float32)
        lv = np.empty(len(me.loops), np.int32)
        me.loops.foreach_get("vertex_index", lv)
        layer = me.uv_layers.new(name="UVMap")
        layer.data.foreach_set("uv", uv[lv].ravel())
    me.update()
    return me


def grid_faces(nu, nv, flip=False):
    """Rejilla (nv filas x nu columnas, fila-major) -> triangulos CCW vistos desde U x V."""
    i, j = np.meshgrid(np.arange(nu - 1), np.arange(nv - 1), indexing="xy")
    a = (j * nu + i).ravel()
    b, c, d = a + 1, a + nu, a + nu + 1
    alt = ((i + j) % 2 == 0).ravel()
    t1 = np.where(alt[:, None], np.stack([a, b, d], 1), np.stack([a, b, c], 1))
    t2 = np.where(alt[:, None], np.stack([a, d, c], 1), np.stack([b, d, c], 1))
    f = np.concatenate([t1, t2])
    return f[:, ::-1] if flip else f


def add_bm(name, bm, mat, col, uv_scale=1.0):
    """bmesh (coords Blender) -> objeto en `col` con UV por proyeccion de caja (metros * uv_scale)."""
    bm.normal_update()
    uvl = bm.loops.layers.uv.verify()
    for f in bm.faces:
        n = f.normal
        ax = max(range(3), key=lambda i: abs(n[i]))
        for l in f.loops:
            p = l.vert.co
            uv = (p.y, p.z) if ax == 0 else ((p.x, p.z) if ax == 1 else (p.x, p.y))
            l[uvl].uv = (uv[0] * uv_scale, uv[1] * uv_scale)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    me.materials.append(mat)
    me.shade_smooth()
    o = bpy.data.objects.new(name, me)
    col.objects.link(o)
    return o


# ------------------------------------------------------------------ exportacion
def patch_glb_alpha(path, mask_names):
    with open(path, "rb") as f:
        data = f.read()
    ln, _ = struct.unpack_from("<II", data, 12)
    js = json.loads(data[20:20 + ln])
    changed = False
    for m in js.get("materials", []):
        if any(m.get("name", "").startswith(n) for n in mask_names) and m.get("alphaMode") != "MASK":
            m["alphaMode"] = "MASK"
            m["alphaCutoff"] = 0.5
            changed = True
    if not changed:
        return
    nb = json.dumps(js, separators=(",", ":")).encode()
    nb += b" " * (-len(nb) % 4)
    rest = data[20 + ln:]
    total = 12 + 8 + len(nb) + len(rest)
    with open(path, "wb") as f:
        f.write(data[:8] + struct.pack("<I", total) + struct.pack("<II", len(nb), 0x4E4F534A) + nb + rest)


def export(col, path, mask=()):
    bpy.ops.object.select_all(action="DESELECT")
    for o in col.objects:
        o.select_set(True)
    bpy.context.view_layer.objects.active = list(col.objects)[0]
    os.makedirs(os.path.dirname(path), exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=False, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=True, export_materials="EXPORT",
        export_image_format="AUTO", export_cameras=False, export_lights=False, export_extras=True)
    if mask:
        patch_glb_alpha(path, mask)
    print(f"[obj] {os.path.basename(path)}: {len(col.objects)} objetos ({os.path.getsize(path) // 1024} KB)")


# ------------------------------------------------------------------ altura del terreno (GLB del mapa)
def read_glb_mesh(path, node_name):
    with open(path, "rb") as f:
        data = f.read()
    ln, _ = struct.unpack_from("<II", data, 12)
    js = json.loads(data[20:20 + ln])
    off = 20 + ln
    bl, _ = struct.unpack_from("<II", data, off)
    binc = data[off + 8:off + 8 + bl]
    node = next(n for n in js["nodes"] if n.get("name") == node_name)
    prim = js["meshes"][node["mesh"]]["primitives"][0]
    acc = js["accessors"][prim["attributes"]["POSITION"]]
    bv = js["bufferViews"][acc["bufferView"]]
    o = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    stride = bv.get("byteStride", 12)
    arr = np.frombuffer(binc, dtype=np.uint8, count=acc["count"] * stride, offset=o).reshape(acc["count"], stride)[:, :12]
    return np.ascontiguousarray(arr).view(np.float32).reshape(-1, 3)


class Terrain:
    """Altura del terreno (rejilla regular de ejes no uniformes) leida del GLB: h(x, z) bilineal."""

    def __init__(self, glb, node="terreno"):
        p = read_glb_mesh(glb, node)
        self.xs = np.unique(np.round(p[:, 0], 4))
        self.zs = np.unique(np.round(p[:, 2], 4))
        ix = np.searchsorted(self.xs, np.round(p[:, 0], 4))
        iz = np.searchsorted(self.zs, np.round(p[:, 2], 4))
        self.H = np.zeros((len(self.zs), len(self.xs)), np.float32)
        self.H[iz, ix] = p[:, 1]

    def __call__(self, x, z):
        x = np.asarray(x, np.float64)
        z = np.asarray(z, np.float64)
        i = np.clip(np.searchsorted(self.xs, x) - 1, 0, len(self.xs) - 2)
        j = np.clip(np.searchsorted(self.zs, z) - 1, 0, len(self.zs) - 2)
        fx = np.clip((x - self.xs[i]) / (self.xs[i + 1] - self.xs[i]), 0, 1)
        fz = np.clip((z - self.zs[j]) / (self.zs[j + 1] - self.zs[j]), 0, 1)
        H = self.H
        return (H[j, i] * (1 - fx) + H[j, i + 1] * fx) * (1 - fz) + (H[j + 1, i] * (1 - fx) + H[j + 1, i + 1] * fx) * fz


def new_collection(name):
    c = bpy.data.collections.new(name)
    bpy.context.scene.collection.children.link(c)
    return c
