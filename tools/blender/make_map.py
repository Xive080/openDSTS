"""Construye el mapa "claro + plaza" replicando en espacio de imagen la foto de referencia (dos capturas N/S apiladas)
y lo exporta a GLB (Blender 5.x sin ventana; ver docs/BLENDER.md, apartado "Mapa completo").

  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude/uploads \\
     org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/make_map.py -- [clave=valor ...]
Claves: tex=/home/deck/DSTS-textures  out=/home/deck/DSTS-textures/maps  ref=<foto.webp/png 751x1252>  dmap=<.dmap a escribir>
        ppm=48 (px/m del suelo horneado)  seed=7  only=terrain|props|forest|dmap
Salidas (FUERA del repo: llevan texturas del juego y de la foto): claro_terreno.glb, claro_casas.glb, claro_bosque.glb.

Metodo (1:1 en espacio de imagen): camara calibrada (tools/blender/photo_ref.py: ver photo_ref.CAM: pitch 37, fov 19,5, dist 33 = escala supuesta 55 px/m);
las mascaras de color de la foto (agua, plaza, tierra, arboles) se rectifican al plano del suelo; la plaza (circuitos, tapa,
discos) y el huerto se hornean con los pixeles de la foto rectificados; casas/jardineras se colocan por interseccion de rayos
con las esquinas medidas a mano (tabla MEASURE); arboles = discos greedy sobre la mascara de arboles.
Convenciones: modelado en coordenadas del motor (X, Y arriba, Z sur) y B() -> Blender (x,-z,y); el exportador (+Y up) las deshace.
Canal _rm del juego: R=rugosidad, G=metal -> se reempaqueta a G=rugosidad, B=metal (orden glTF) antes del Principled BSDF.
"""
import json
import math
import os
import struct
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import photo_ref as PR  # noqa: E402

ARGS = dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)
TEX = ARGS.get("tex", "/home/deck/DSTS-textures")
OUT = ARGS.get("out", "/home/deck/DSTS-textures/maps")
REF = ARGS.get("ref", "/home/deck/.claude/uploads/05277c64-bdc4-43b0-91e1-95442a9ed3e9/768fc779-image.webp")
DMAP = ARGS.get("dmap", "/home/deck/DSTS-engine/crates/world/examples/maps/claro_completo.dmap")
PPM = int(ARGS.get("ppm", 96))
SEED = int(ARGS.get("seed", 7))
ONLY = ARGS.get("only", "")
LEGACY = ARGS.get("legacy", "0") == "1"      # 1: agua/pared_roca/rocas/casas/bosque antiguos (ya sustituidos por obj_estanque/obj_acantilado/obj_*.py/obj_arboles.py)
TILE_M = 2.0            # metros por repeticion de la hierba (escala del mapa: casas de ~2,5 m)
GAIN = np.array([float(v) for v in ARGS.get("gain", "1,1,1").split(",")], np.float32)   # de-lit: albedo = foto * gain
ZN = PR.ZN              # objetivo z de la captura Norte (la Sur apunta a z=0); ver photo_ref.py / docs/BLENDER.md
os.makedirs(OUT, exist_ok=True)

def B(v):
    return Vector((v[0], -v[2], v[1]))


class Noise:
    def __init__(self, seed, n=256):
        self.t = np.random.default_rng(seed).random((n, n)).astype(np.float32)
        self.n = n

    def __call__(self, x, z):
        x = np.asarray(x, np.float32)
        z = np.asarray(z, np.float32)
        x0, z0 = np.floor(x), np.floor(z)
        fx, fz = x - x0, z - z0
        fx, fz = fx * fx * (3 - 2 * fx), fz * fz * (3 - 2 * fz)
        xi, zi = x0.astype(np.int32) % self.n, z0.astype(np.int32) % self.n
        x1, z1 = (xi + 1) % self.n, (zi + 1) % self.n
        t = self.t
        a, b, c, d = t[zi, xi], t[zi, x1], t[z1, xi], t[z1, x1]
        return (a * (1 - fx) + b * fx) * (1 - fz) + (c * (1 - fx) + d * fx) * fz


def fbm(x, z, k=0, octs=3):
    out, amp, tot = 0.0, 1.0, 0.0
    for o in range(octs):
        out = out + amp * NZ[k](x * 2 ** o + 17.3 * o, z * 2 ** o - 9.1 * o)
        tot += amp
        amp *= 0.5
    return out / tot


def sstep(t):
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3 - 2 * t)


def sstep2(a, b, x):
    return sstep((np.asarray(x) - a) / (b - a))


def load_png(name):
    p = name if os.path.isabs(name) else os.path.join(TEX, name + ".png")
    im = bpy.data.images.load(p, check_existing=False)
    w, h = im.size
    a = np.empty(w * h * 4, np.float32)
    im.pixels.foreach_get(a)
    bpy.data.images.remove(im)
    return a.reshape(h, w, 4)


def pool(a, k):
    if k <= 1:
        return a
    h, w = a.shape[:2]
    return a.reshape(h // k, k, w // k, k, a.shape[2]).mean((1, 3))


def new_img(name, arr, srgb=True):
    h, w = arr.shape[:2]
    im = bpy.data.images.new(name, w, h, alpha=True)
    im.colorspace_settings.name = "sRGB" if srgb else "Non-Color"   # ANTES de escribir los pixeles (ver docs/BLENDER.md)
    im.pixels.foreach_set(np.ascontiguousarray(arr, np.float32).ravel())
    im.pack()
    return im


def orm_from_rm(rm):
    """_rm del juego (R=rugosidad, G=metal) -> ORM glTF (R=oclusion 1, G=rugosidad, B=metal)."""
    o = np.ones_like(rm)
    o[..., 1] = rm[..., 0]
    o[..., 2] = rm[..., 1]
    return o


def make_mat(name, base=None, orm=None, nrm=None, alpha=None, color=(1, 1, 1, 1), rough=0.9, metal=0.0, blend=False):
    """Principled BSDF con Image Texture enlazadas como el exportador glTF espera."""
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


def make_mesh(name, verts, faces, mats=(), face_mat=None, uv_fn=None, normals=None, smooth=True):
    """verts (N,3) motor; faces (F,3) int; uv_fn(pos_por_loop (L,3), mat_por_loop (L,)) -> (L,2)."""
    verts = np.asarray(verts, np.float64)
    b = np.stack([verts[:, 0], -verts[:, 2], verts[:, 1]], 1)
    me = bpy.data.meshes.new(name)
    me.from_pydata(b.tolist(), [], np.asarray(faces).tolist())
    me.update()
    for m in mats:
        me.materials.append(m)
    nf = len(me.polygons)
    fm = np.zeros(nf, np.int32) if face_mat is None else np.asarray(face_mat, np.int32)
    me.polygons.foreach_set("material_index", fm)
    if smooth:
        me.shade_smooth()
    if uv_fn is not None:
        lv = np.empty(len(me.loops), np.int32)
        me.loops.foreach_get("vertex_index", lv)
        lf = np.repeat(np.arange(nf), 3)
        uv = np.asarray(uv_fn(verts[lv], fm[lf]), np.float32)
        layer = me.uv_layers.new(name="UVMap")
        layer.data.foreach_set("uv", uv.ravel())
    if normals is not None:
        nn = np.asarray(normals, np.float64)
        nb = np.stack([nn[:, 0], -nn[:, 2], nn[:, 1]], 1)
        me.normals_split_custom_set_from_vertices(nb.tolist())
    return me


def grid_faces(nx, nz, flip=False):
    i, j = np.meshgrid(np.arange(nx - 1), np.arange(nz - 1), indexing="xy")
    a = (j * nx + i).ravel()
    b, c, d = a + 1, a + nx, a + nx + 1
    alt = ((i + j) % 2 == 0).ravel()
    t1 = np.where(alt[:, None], np.stack([a, c, d], 1), np.stack([a, c, b], 1))
    t2 = np.where(alt[:, None], np.stack([a, d, b], 1), np.stack([b, c, d], 1))
    f = np.concatenate([t1, t2])
    # orientacion: normal hacia +Y (motor); sin culling no importa, pero los normales personalizados mandan
    return f[:, ::-1] if flip else f


def add_obj(name, me, col):
    o = bpy.data.objects.new(name, me)
    col.objects.link(o)
    return o


# Color de la hierba (albedo; el motor la ilumina): oliva apagado. Media objetivo medida en la foto ~(100,115,72)/255 una vez iluminada.
GRASS_ALB = np.array([float(v) for v in ARGS.get("grass", "0.29,0.375,0.135").split(",")], np.float32)
DIRT_ALB = np.array([float(v) for v in ARGS.get("dirt", "0.66,0.50,0.40").split(",")], np.float32)   # arena/tierra rosada de la foto (157,132,104)/255 -> de-lit


def grass_tile():
    """Textura de hierba del juego reescalada a la media oliva GRASS_ALB (solo la usa la ladera exterior)."""
    g = pool(load_png("grass_01_c")[..., :3], 2)
    g = g / np.maximum(g.mean((0, 1)), 1e-3) * GRASS_ALB
    return np.clip(g, 0, 1)


def soil_tile(tint):
    s = pool(load_png("soil_01_c")[..., :3], 2) * np.array(tint, np.float32)
    return np.clip(s, 0, 1)


def rock_tile():
    r = pool(load_png("d07cliff01_c")[..., :3], 2)          # 2048 -> 1024
    return np.clip(r * np.array([1.95, 1.5, 1.05], np.float32), 0, 1)


def tsample(T, X, Z, tm):
    th, tw = T.shape[:2]
    ix = np.floor(((X / tm) % 1.0) * tw).astype(np.int32) % tw
    iy = np.floor(((Z / tm) % 1.0) * th).astype(np.int32) % th
    return T[iy, ix]


def seg_dist(X, Z, pts):
    d = np.full(np.broadcast(X, Z).shape, 1e9, np.float32)
    for (ax, az), (bx, bz) in zip(pts[:-1], pts[1:]):
        vx, vz = bx - ax, bz - az
        t = np.clip(((X - ax) * vx + (Z - az) * vz) / (vx * vx + vz * vz), 0, 1)
        d = np.minimum(d, np.hypot(X - (ax + t * vx), Z - (az + t * vz)))
    return d


def leaf_variants():
    """Texturas del follaje con un matiz propio por variante (conserva el alfa)."""
    out = {}
    for key, ca, rm, n, tint in (("A", "leaf_02_ca", "leaf_02_rm", "leaf_02_n", (1.05, 1.12, 0.82)),
                                 ("B", "leaf_03_ca", "leaf_03_rm", "leaf_03_n", (1.08, 1.12, 0.80)),
                                 ("C", "d1401leaf_03_ca", "leaf_03_rm", "leaf_03_n", (1.0, 1.1, 0.78))):
        c = load_png(ca)
        c[..., :3] = np.clip(c[..., :3] * np.array(tint, np.float32), 0, 1)
        out[key] = make_mat("hoja_" + key, base=new_img("hoja_c_" + key, c), orm=new_img("hoja_orm_" + ca + rm, orm_from_rm(load_png(rm)), False),
                            nrm=new_img("hoja_n_" + n, load_png(n), False), alpha=True)
    return out


def import_glb(path):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path, merge_vertices=False)
    new = [o for o in bpy.data.objects if o not in before]
    meshes = [o for o in new if o.type == "MESH" and len(o.data.materials) > 0]   # descarta las formas de hueso (Icosphere)
    for o in meshes:
        mw = o.matrix_world.copy()
        o.parent = None
        for m in list(o.modifiers):
            o.modifiers.remove(m)
        o.vertex_groups.clear()
        o.data.transform(mw)
        o.matrix_world = o.matrix_world.__class__.Identity(4)
    for o in new:
        if o not in meshes:
            bpy.data.objects.remove(o)
    return meshes


def decimate(o, ratio):
    if ratio >= 0.999:
        return
    md = o.modifiers.new("dec", "DECIMATE")
    md.ratio = ratio
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    o.modifiers.remove(md)
    o.data = me


def tri_count(o):
    return sum(len(p.vertices) - 2 for p in o.data.polygons)


def unlink_all(o):
    for c in list(o.users_collection):
        c.objects.unlink(o)


def join(objs, name):
    for c in bpy.data.collections:
        pass
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    objs[0].name = name
    objs[0].data.name = name
    return objs[0]


def cull(o, keep, seed):
    """Borra triangulos al azar (el follaje son tarjetas con alfa: densas y solapadas, aguanta el aclareo)."""
    import random as _r
    rg = _r.Random(seed)
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if rg.random() > keep], context="FACES_ONLY")
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    bm.to_mesh(o.data)
    bm.free()


def bbox(o):
    c = np.array([tuple(v.co) for v in o.data.vertices])
    return c.min(0), c.max(0)


def far_tree(name, key, tmpl_bb, trunk_mat, leaf_color, seed):
    """LOD lejano: tronco prismatico + 3 copas (icosferas deformadas, ~800 triangulos)."""
    rg = np.random.default_rng(seed)
    (lo, hi) = tmpl_bb
    cen = (lo + hi) / 2
    half = (hi - lo) / 2
    bm = bmesh.new()
    uv = bm.loops.layers.uv.new("UVMap")
    # tronco
    h = lo[2] + (hi[2] - lo[2]) * 0.55
    rings = []
    for r, z in ((0.55, 0.0), (0.28, h)):
        rings.append([bm.verts.new((r * math.cos(i * math.pi / 4), r * math.sin(i * math.pi / 4), z)) for i in range(8)])
    for i in range(8):
        j = (i + 1) % 8
        f = bm.faces.new((rings[0][i], rings[0][j], rings[1][j], rings[1][i]))
        f.material_index = 0
        for lp, (u, v) in zip(f.loops, ((i / 8, 0), ((i + 1) / 8, 0), ((i + 1) / 8, h / 4), (i / 8, h / 4))):
            lp[uv].uv = (u * 3, v)
    cmat = len(bm.verts)
    first_canopy = len(bm.faces)
    for k in range(3):
        off = np.array([rg.uniform(-0.35, 0.35) * half[0], rg.uniform(-0.35, 0.35) * half[1], (0.15 if k == 0 else rg.uniform(-0.1, 0.3)) * half[2]])
        sc = np.array([half[0] * (0.78 if k else 0.9), half[1] * (0.78 if k else 0.9), half[2] * (0.62 if k else 0.7)])
        g = bmesh.ops.create_icosphere(bm, subdivisions=3, radius=1.0)
        for v in g["verts"]:
            d = 1 + 0.22 * (rg.random() - 0.5)
            v.co = (v.co.x * sc[0] * d + cen[0] + off[0], v.co.y * sc[1] * d + cen[1] + off[1], v.co.z * sc[2] * d + cen[2] + off[2])
    for f in list(bm.faces)[first_canopy:]:
        f.material_index = 1
        for lp in f.loops:
            lp[uv].uv = (0.5, 0.5)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    me.materials.append(trunk_mat)
    me.materials.append(leaf_color)
    me.shade_smooth()
    return me


def tree_templates(LEAF):
    """Devuelve {clave: (cerca, medio, lejos)} (mallas) y la malla del arbusto. 3 arboles del juego (A, B, C)."""
    T = {}
    trunk_c = new_img("trunk_c", load_png("trunk_03_c"))
    trunk_n = new_img("trunk_n", load_png("trunk_03_n"), False)
    trunk_orm = new_img("trunk_orm", orm_from_rm(load_png("trunk_03_rm")), False)
    trunk_mat = make_mat("tronco", base=trunk_c, orm=trunk_orm, nrm=trunk_n)
    files = {"A": "d1401treel01.glb", "B": "t0301treel03.glb", "C": "d1401treel03.glb"}
    # el tronco de A (2,2 k triangulos) se reutiliza en B y C (sus troncos tienen 9,7 k)
    parts = {}
    for key, fn in files.items():
        for o in import_glb(os.path.join(TEX, "models", fn)):
            trunk = any("trunk" in m.name for m in o.data.materials)
            o.data.materials.clear()
            o.data.materials.append(trunk_mat if trunk else LEAF[key])
            unlink_all(o)
            COL_TPL.objects.link(o)
            parts[(key, "trunk" if trunk else "leaf")] = o
    trunk_a = parts[("A", "trunk")]
    leaf_col = {}
    for key, ca in (("A", "leaf_02_ca"), ("B", "leaf_03_ca"), ("C", "d1401leaf_03_ca")):
        c = load_png(ca)
        msk = c[..., 3] > 0.5
        rgb = c[..., :3][msk].mean(0) * np.array({"A": (1.05, 1.12, 0.82), "B": (1.08, 1.12, 0.80), "C": (1.0, 1.1, 0.78)}[key]) * 0.75
        lin = np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)
        leaf_col[key] = make_mat("copa_lejos_" + key, color=(float(lin[0]), float(lin[1]), float(lin[2]), 1.0), rough=0.9)
    bush = None
    for key in "ABC":
        leaf = parts[(key, "leaf")]
        tr = trunk_a if key != "A" else parts[("A", "trunk")]
        # cerca: original completo (tronco de A + follaje propio)
        near_tr = bpy.data.meshes.new_from_object(tr)
        near = bpy.data.objects.new(f"arbol_{key}_cerca", leaf.data.copy())
        COL_TPL.objects.link(near)
        tmp = bpy.data.objects.new("t_tr", near_tr)
        COL_TPL.objects.link(tmp)
        if key != "A":      # ajusta la altura del tronco de A a la del arbol B/C
            lo, hi = bbox(leaf)
            tlo, thi = bbox(tr)
            k = (hi[2] * 0.55) / max(thi[2], 1e-3) if hi[2] > 0 else 1.0
        near_all = join([near, tmp], f"arbol_{key}_cerca")
        print(f"[make_map] arbol {key} cerca: {tri_count(near_all)} triangulos")
        # medio: la mitad de los triangulos del follaje
        mid_leaf = bpy.data.objects.new(f"mid_{key}", leaf.data.copy())
        COL_TPL.objects.link(mid_leaf)
        cull(mid_leaf, 0.5, 11)
        mid_tr = bpy.data.objects.new("mid_tr", bpy.data.meshes.new_from_object(tr))
        COL_TPL.objects.link(mid_tr)
        mid = join([mid_leaf, mid_tr], f"arbol_{key}_medio")
        print(f"[make_map] arbol {key} medio: {tri_count(mid)} triangulos")
        # lejos
        far = bpy.data.objects.new(f"arbol_{key}_lejos", far_tree(f"arbol_{key}_lejos", key, bbox(leaf), trunk_mat, leaf_col[key], 5))
        COL_TPL.objects.link(far)
        print(f"[make_map] arbol {key} lejos: {tri_count(far)} triangulos")
        T[key] = (near_all.data, mid.data, far.data)
        if key == "A":
            bo = bpy.data.objects.new("bush_tmp", leaf.data.copy())
            COL_TPL.objects.link(bo)
            cull(bo, 0.08, 3)
            me = bo.data
            ys = np.array([v.co.z for v in me.vertices])
            for v in me.vertices:
                v.co.z -= ys.min() - 0.25
            bush = me
            bpy.data.objects.remove(bo)
            print(f"[make_map] arbusto: {len(me.polygons)} triangulos")
    return T, bush


def patch_glb_alpha(path, mask_names):
    """Fija alphaMode MASK (corte 0.5) en los materiales con esos nombres si el exportador no lo hizo."""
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


def export(col, name, mask=()):
    bpy.ops.object.select_all(action="DESELECT")
    for o in col.objects:
        o.select_set(True)
    bpy.context.view_layer.objects.active = list(col.objects)[0]
    path = os.path.join(OUT, name)
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=False, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=True, export_materials="EXPORT",
        export_image_format="AUTO", export_cameras=False, export_lights=False, export_extras=True)
    patch_glb_alpha(path, mask)
    print(f"[make_map] {name}: {len(col.objects)} objetos -> {path} ({os.path.getsize(path) // 1024} KB)")


def quat_y(deg):
    a = math.radians(deg) / 2
    return (0.0, math.sin(a), 0.0, math.cos(a))


# ---------------------------------------------------------------------------------------------------------------
# Mundo derivado de la foto
# ---------------------------------------------------------------------------------------------------------------
NZ = [Noise(SEED + 31 * i) for i in range(6)]
WATER_Y = -0.12
WATER_PLANE = -0.45      # altura de la superficie del estanque (obj_estanque.WATER_Y): el agua queda por debajo del suelo -> el borde de roca se ve sobre ella
SEAM_ROW = 520        # filas >= 560 de la captura N se toman de la S


def cam_target(half):
    return (0.0, 0.0, ZN) if half == "N" else (0.0, 0.0, 0.0)


class Photo:
    """Mascaras de la foto + rectificacion al suelo (y=0)."""

    def __init__(self):
        ref = PR.load_ref(REF)
        self.ref = ref
        self.half = {"N": ref[:PR.HN], "S": ref[PR.S_ROW0:PR.S_ROW0 + PR.HN]}
        self.cls = {}
        for h, im in self.half.items():
            c = PR.classes(im)
            r, g, b = [im[..., i] * 255 for i in range(3)]
            gray_b = PR.box_blur(c["gray"], 12)
            plaza = (gray_b > 0.36).astype(np.float32)
            plaza_core = gray_b > 0.55
            if h == "N":
                plaza[:480] = 0          # en la captura N la plaza solo asoma por abajo; lo gris de arriba es el bano/losa/puerta
                plaza_core[:480] = False
                gray_b[:480] = 0
            dirt = (PR.box_blur(c["dirt"], 4) > 0.30) & ~plaza_core
            water = PR.box_blur(c["water"], 3) > 0.5
            tree = PR.box_blur(c["tree"], 5) > 0.62
            field = np.zeros_like(plaza, bool)
            if h == "N":
                field[138:205, 178:315] = True
                field &= (PR.box_blur(c["dirt"], 3) > 0.25) | (c["lum"] < 140)
            nong = PR.box_blur((PR.box_blur(c["tree"], 5) > 0.45).astype(np.float32), 6) > 0.15
            if h == "N":
                nong[186:430, 0:472] = True       # casas, baño y cobertizo (se cubren con su propia geometria)
                nong[:54, 330:] = True            # pared de roca
                nong[field] = False if False else nong[field]
            if h == "S":
                nong[:70] = nong[:70]
            objm = np.zeros_like(plaza, bool)           # objetos de la foto que NO son suelo (se sustituyen por geometria): sin tierra/plaza horneada ahi
            if h == "N":
                objm[140:432, 0:472] = True               # bano, caseta, casa, cobertizo, huerto, vallas, losa
                objm[140:245, 400:570] = True             # jardineras
                objm[:56, 330:] = True                    # pared de roca
            line = ((r - b) > 20) & (c["lum"] > 118) & (gray_b > 0.30)
            self.cls[h] = dict(objm=PR.box_blur(objm.astype(np.float32), 3), line=PR.box_blur(line.astype(np.float32), 1), nong=PR.box_blur(nong.astype(np.float32), 3), plaza=PR.box_blur(plaza, 2), dirt=PR.box_blur(dirt.astype(np.float32), 2), water=PR.box_blur(water.astype(np.float32), 2),
                               tree=tree, field=field)
        # extension del mundo visible
        pts = []
        for h in "NS":
            for (u, v) in ((0, 0), (PR.W - 1, 0), (0, PR.HN - 1), (PR.W - 1, PR.HN - 1)):
                pts.append(PR.unproject(u, v, cam_target(h)))
        pts = np.array(pts)
        self.xmax = float(np.abs(pts[:, 0]).max())
        self.z0, self.z1 = float(pts[:, 2].min()), float(pts[:, 2].max())

    def world_maps(self, ppm):
        """Rejilla de horneado: devuelve dict con arrays (nz,nx) de plaza, tierra, agua, huerto, rgb (foto) y validez."""
        x0 = -math.ceil(self.xmax) - 1.0
        x1 = -x0
        z0 = math.floor(self.z0) - 1.0
        z1 = math.ceil(self.z1) + 1.0
        nx, nz = int((x1 - x0) * ppm), int((z1 - z0) * ppm)
        out = {k: np.zeros((nz, nx), np.float32) for k in ("plaza", "dirt", "water", "field", "valid", "nong", "line", "objm")}
        out["rgb"] = np.zeros((nz, nx, 3), np.float32)
        xs = x0 + (np.arange(nx) + 0.5) / ppm
        for r0 in range(0, nz, 256):
            zs = z0 + (np.arange(r0, min(nz, r0 + 256)) + 0.5) / ppm
            Xg, Zg = np.meshgrid(xs, zs)
            Pw = np.stack([Xg, np.zeros_like(Xg), Zg], -1)
            got = np.zeros(Xg.shape, bool)
            sl = slice(r0, r0 + len(zs))
            for h in "NS":
                (px, _) = PR.project(Pw, cam_target(h))
                u, v = px[..., 0], px[..., 1]
                use = ~got & (u >= 0) & (u < PR.W) & (v >= 0) & (v < PR.HN)
                if h == "N":
                    use &= v < SEAM_ROW
                else:
                    use &= v > 4
                for k in ("plaza", "dirt", "nong", "line", "objm"):
                    a, ok = PR.sample_half(self.cls[h][k], u, v)
                    out[k][sl][use] = a[use]
                # el agua se rectifica al plano de la superficie (WATER_PLANE), no al suelo: los bordes de la orilla quedan donde la foto los ve
                (pw, _) = PR.project(Pw + np.array([0.0, WATER_PLANE, 0.0]), cam_target(h))
                a, ok = PR.sample_half(self.cls[h]["water"], pw[..., 0], pw[..., 1])
                out["water"][sl][use] = a[use]
                a, ok = PR.sample_half(self.cls[h]["field"].astype(np.float32), u, v)
                out["field"][sl][use] = a[use]
                a = PR.bilinear(self.half[h], u, v)
                out["rgb"][sl][use] = a[use]
                out["valid"][sl][use] = 1
                got |= use
        out["x0"], out["z0"], out["ppm"], out["nx"], out["nz"] = x0, z0, ppm, nx, nz
        return out


class W:
    """Estado global del mundo (rellenado por init_world)."""
    pass


def init_world():
    ph = Photo()
    W.photo = ph
    W.m = ph.world_maps(PPM)
    m = W.m
    # agua suavizada (para la depresion) y borde de la zona valida
    W.water_b = PR.box_blur(m["water"], int(0.45 * PPM))
    W.x0, W.z0, W.ppm = m["x0"], m["z0"], PPM
    W.x1, W.z1 = m["x0"] + m["nx"] / PPM, m["z0"] + m["nz"] / PPM
    # acantilado: franja superior de la captura N a la derecha de x_px=335, base en la fila ~46
    base = PR.unproject(np.array([335.0, 540.0, 700.0]), np.array([46.0, 46.0, 46.0]), cam_target("N"))
    W.cliff_x0 = float(base[0, 0])
    W.cliff_z = float(base[1:, 2].mean())
    print(f"[make_map] mundo x +-{ph.xmax:.1f} z {ph.z0:.1f}..{ph.z1:.1f}; acantilado z={W.cliff_z:.1f} desde x={W.cliff_x0:.1f}")


def samp(a, x, z):
    ix = np.clip(((np.asarray(x) - W.x0) * W.ppm).astype(int), 0, a.shape[1] - 1)
    iz = np.clip(((np.asarray(z) - W.z0) * W.ppm).astype(int), 0, a.shape[0] - 1)
    return a[iz, ix]


def outside_d(x, z):
    """Distancia (m) fuera del rectangulo jugable (0 dentro)."""
    dx = np.maximum(np.maximum(W.x0 + 0.5 - x, x - (W.x1 - 0.5)), 0)
    dz = np.maximum(np.maximum(W.z0 + 0.5 - z, z - (W.z1 - 0.5)), 0)
    return np.hypot(dx, dz)


def cliff_ramp(x, z):
    t = np.clip((W.cliff_z - 0.4 * (NZ[1](np.asarray(x) * 0.2, 1.3) - 0.5) * 2 - z) / 3.2, 0, 1)
    xm = sstep2(W.cliff_x0 - 1.5, W.cliff_x0 + 2.5, x)
    return t * t * (3 - 2 * t) * xm


def height(x, z):
    x = np.asarray(x, np.float64)
    z = np.asarray(z, np.float64)
    h = np.zeros(np.broadcast(x, z).shape)
    d = outside_d(x, z)
    h = h + sstep2(0.0, 7.0, d) ** 1.5 * (7.0 + 5.0 * fbm(x / 5, z / 5, 3))      # colinas que encierran el mapa
    h = h + (fbm(x / 7, z / 7, 4) - 0.5) * 0.12                                   # relieve casi plano
    wb = samp(W.water_b, x, z)
    h = h + (-1.1) * sstep2(0.30, 0.85, wb) * (1 - sstep2(0.0, 2.0, d))
    h = h + cliff_ramp(x, z) * (5.5 + (fbm(x / 2.5, z / 2.5, 1) - 0.5) * 1.0)
    return h


def normal_of(x, z, e=0.25):
    hx = (height(x + e, z) - height(x - e, z)) / (2 * e)
    hz = (height(x, z + e) - height(x, z - e)) / (2 * e)
    n = np.stack([-hx, np.ones_like(hx), -hz], -1)
    return n / np.linalg.norm(n, axis=-1, keepdims=True)


# ---------------------------------------------------------------------------------------------------------------
# Suelo horneado
# ---------------------------------------------------------------------------------------------------------------
def lowpass(a, rad):
    return np.stack([PR.box_blur(a[..., i], rad) for i in range(a.shape[-1])], -1)


def grass_albedo(X, Z):
    """Hierba procedural (albedo): oliva apagado, desviacion de luminancia ~16 % repartida en 4 escalas (parches 6 m, matas 1 m,
    mechones 10 cm, brizna 2-4 cm con orientacion aleatoria), parches secos suaves (ocre apagado) y deriva de matiz. Sin amarillos saturados."""
    v1 = fbm(X / 7.0, Z / 7.0, 0, 3) - 0.5
    v2 = fbm(X / 1.1, Z / 1.1, 2, 3) - 0.5
    v3 = fbm(X / 0.11, Z / 0.11, 3, 2) - 0.5
    f1 = NZ[5](X / 0.017, Z / 0.017) - 0.5               # grano de 1-2 texeles (isotropo como la foto)
    f2 = NZ[4](X / 0.011, Z / 0.013) - 0.5
    f3 = NZ[1](X / 0.034 + 7.3, Z / 0.031 - 3.1) - 0.5
    speck = sstep2(0.80, 0.97, NZ[3](X / 0.016 + 11.1, Z / 0.016)) * 0.55       # puntas de brizna secas/claras
    lum = 1.0 + 0.20 * v1 + 0.22 * v2 + 0.10 * v3 + 0.30 * f1 + 0.26 * f2 + 0.12 * f3 + speck * 0.4   # el grano fino real lo pone el shader (bit 32768)
    blade = f2
    hue = (fbm(X / 4.0, Z / 4.0, 1, 2) - 0.5)
    col = GRASS_ALB[None, None, :] * lum[..., None]
    col[..., 0] *= 1 + 0.10 * hue
    col[..., 2] *= 1 - 0.10 * hue
    dry = sstep2(0.58, 0.82, fbm(X / 3.2, Z / 3.2, 4, 3)) * 0.40            # parches secos suaves
    dry_col = np.array([0.40, 0.37, 0.21], np.float32)[None, None, :] * (0.9 + 0.2 * f1[..., None])
    col = col + (dry_col - col) * dry[..., None]
    return col


def dirt_albedo(X, Z):
    """Arena/tierra rosada procedural: grano fino + guijarros + manchas, color medido en la foto (157,132,104)."""
    v1 = fbm(X / 2.5, Z / 2.5, 0, 3) - 0.5
    v2 = fbm(X / 0.35, Z / 0.35, 2, 3) - 0.5
    f1 = NZ[5](X / 0.03, Z / 0.03) - 0.5
    f2 = NZ[3](X / 0.012, Z / 0.012) - 0.5
    peb = sstep2(0.66, 0.8, NZ[4](X / 0.07, Z / 0.07))                      # guijarros claros
    lum = 1.0 + 0.26 * v1 + 0.22 * v2 + 0.30 * f1 + 0.22 * f2
    col = DIRT_ALB[None, None, :] * lum[..., None]
    col = col + (np.array([0.78, 0.66, 0.55], np.float32)[None, None, :] - col) * (0.30 * peb[..., None])
    col[..., 1] *= 1 + 0.06 * v1
    return col


def bake_ground():
    """Suelo del claro: hierba y arena PROCEDURALES (detalle fino, sin pixeles de la foto) con las mascaras de la foto
    (plaza, tierra) rectificadas; la plaza horneada es solo la base bajo plaza.glb. Las zonas con objetos proyectados en la foto
    (casas, bano, huerto, jardineras, vallas, losa) quedan como hierba: ya no se cuelan restos aplanados."""
    m = W.m
    nz_, nx_ = m["nz"], m["nx"]
    img = np.empty((nz_, nx_, 4), np.float32)
    img[..., 3] = 1
    nimg = np.empty((nz_, nx_, 4), np.float32)
    nimg[..., 3] = 1
    xs = (W.x0 + (np.arange(nx_) + 0.5) / PPM).astype(np.float32)
    pad = 6
    for r0 in range(0, nz_, 256):
        r1 = min(nz_, r0 + 256)
        a0, a1 = max(0, r0 - pad), min(nz_, r1 + pad)
        zs = (W.z0 + (np.arange(a0, a1) + 0.5) / PPM).astype(np.float32)
        X, Z = xs[None, :], zs[:, None]
        rgb = m["rgb"][a0:a1]
        valid = m["valid"][a0:a1]
        col = grass_albedo(X, Z)
        # tierra/arena: mascara de la foto (fuera de objetos) con borde irregular
        obj = np.clip(m["objm"][a0:a1] * 1.5, 0, 1)
        dm = PR.box_blur(m["dirt"][a0:a1], 2) * (1 - obj) * valid
        edge_n = (NZ[3](X / 0.12, Z / 0.12) - 0.5) * 0.35 + (NZ[2](X / 0.04, Z / 0.04) - 0.5) * 0.2
        dmask = sstep2(0.42, 0.58, dm + edge_n * (dm > 0.02))
        dmask = dmask * (1 - sstep2(0.3, 0.7, PR.box_blur(m["water"][a0:a1], 2)))
        col = col + (dirt_albedo(X, Z) - col) * dmask[..., None]
        # plaza (solo base bajo plaza.glb): lineas nitidas y hormigon
        plaza = np.clip((PR.box_blur(m["plaza"][a0:a1], 2) - 0.35) * 5, 0, 1) * valid
        line_f = PR.box_blur(m["line"][a0:a1], 2)
        line = sstep((line_f - 0.30) / 0.22) * plaza
        conc = np.array([0.50, 0.52, 0.56], np.float32) * (0.85 + 0.3 * fbm(X / 1.5, Z / 1.5, 1, 3)[..., None]) * (1 + 0.14 * (NZ[5](X / 0.09, Z / 0.09)[..., None] - 0.5))
        beige = np.array([0.80, 0.72, 0.52], np.float32) * (0.9 + 0.2 * NZ[2](X / 0.2, Z / 0.2)[..., None])
        pc = (conc + (beige - conc) * line[..., None]) * GAIN
        col = col + (pc - col) * (plaza * (1 - 0.9 * dmask))[..., None]
        # pared de roca
        ramp = cliff_ramp(X, Z)
        col = col + (tsample(rock_tile(), X, Z, 3.0) - col) * sstep((ramp - 0.01) / 0.05)[..., None]
        # talud empinado de la orilla del estanque (la foto muestra ahi un borde de roca oscura con vetas): color de roca por pendiente
        e_ = 0.06
        gxh = (height(X + e_, Z) - height(X - e_, Z)) / (2 * e_)
        gzh = (height(X, Z + e_) - height(X, Z - e_)) / (2 * e_)
        slope = np.hypot(gxh, gzh)
        rim = sstep2(0.7, 1.6, slope) * (1 - sstep((ramp - 0.01) / 0.05)) * (1 + 0 * Z)
        rn = fbm(X / 0.25, Z / 0.25, 2, 4)
        rock_c = np.array([0.20, 0.13, 0.09], np.float32)[None, None, :] + np.array([0.42, 0.32, 0.25], np.float32)[None, None, :] * sstep2(0.35, 0.75, rn)[..., None]
        col = col + (rock_c * (0.8 + 0.4 * NZ[5](X / 0.05, Z / 0.05))[..., None] - col) * np.clip(rim * 1.3, 0, 1)[..., None]
        sl = slice(r0 - a0, r0 - a0 + (r1 - r0))
        img[r0:r1, :, :3] = np.clip(col[sl], 0, 1)
        # normal: grano de hierba/arena + relieve de las lineas de la plaza
        gh = 0.6 * (NZ[5](X / 0.017, Z / 0.017) - 0.5) + 0.5 * (NZ[4](X / 0.011, Z / 0.013) - 0.5) + 0.3 * (NZ[1](X / 0.034 + 7.3, Z / 0.031 - 3.1) - 0.5)
        hgt = line * 0.9 + gh * (1 - plaza) * 1.2 + 0.15 * NZ[4](X / 0.05, Z / 0.05) * plaza
        gx = (np.roll(hgt, -1, 1) - np.roll(hgt, 1, 1)) * (PPM / 2) * 0.012
        gz = (np.roll(hgt, -1, 0) - np.roll(hgt, 1, 0)) * (PPM / 2) * 0.012
        n = np.stack([-gx, -gz, np.ones_like(gx)], -1)
        n = n / np.linalg.norm(n, axis=-1, keepdims=True)
        nimg[r0:r1, :, :3] = (n[sl] * 0.5 + 0.5)
    return img, nimg


scene = bpy.context.scene
for o in list(bpy.data.objects):
    bpy.data.objects.remove(o)
COL_T = bpy.data.collections.new("terreno_export")
COL_F = bpy.data.collections.new("bosque_export")
COL_P = bpy.data.collections.new("casas_export")
COL_TPL = bpy.data.collections.new("plantillas")
for c in (COL_T, COL_F, COL_P, COL_TPL):
    scene.collection.children.link(c)


def terrain_axes(a0, a1, fine, coarse=1.5, ext=34.0):
    left = np.arange(a0 - ext, a0 - 1e-6, coarse)
    mid = np.arange(a0, a1 + 1e-6, fine)
    right = np.arange(a1 + coarse, a1 + ext + 1e-6, coarse)
    return left, mid, right


def build_materials():
    M = {}
    alb, nrm = bake_ground()
    M["suelo"] = make_mat("claro_suelo", base=new_img("claro_suelo_bake", alb), nrm=new_img("claro_suelo_n", nrm, False), rough=0.9)
    g = grass_tile()
    g4 = np.concatenate([g, np.ones(g.shape[:2] + (1,), np.float32)], -1)
    M["hierba"] = make_mat("claro_hierba", base=new_img("claro_hierba_tile", g4), rough=0.95)
    rc = np.concatenate([rock_tile(), np.ones((1024, 1024, 1), np.float32)], -1)
    rn = pool(load_png("d03cliff01_n"), 4)
    rr_ = pool(load_png("d03cliff01_rm"), 2)
    M["roca"] = make_mat("claro_roca", base=new_img("claro_roca_c", rc), orm=new_img("claro_roca_orm", orm_from_rm(rr_), False),
                         nrm=new_img("claro_roca_n", rn, False))
    M["agua"] = make_mat("claro_agua", color=(0.004, 0.05, 0.08, 0.92), rough=0.35, blend=True)
    M["agua"].node_tree.nodes["Principled BSDF"].inputs["Alpha"].default_value = 0.92
    return M


def build_terrain(M):
    xl, xm, xr = terrain_axes(W.x0, W.x1, 0.5)
    zl, zm, zr = terrain_axes(W.z0, W.z1, 0.5)
    xs, zs = np.concatenate([xl, xm, xr]), np.concatenate([zl, zm, zr])
    X, Z = np.meshgrid(xs, zs, indexing="xy")
    H = height(X, Z)
    verts = np.stack([X.ravel(), H.ravel(), Z.ravel()], 1)
    nrm = normal_of(X.ravel(), Z.ravel())
    faces = grid_faces(len(xs), len(zs), flip=True)
    cen = verts[faces].mean(1)
    inside = (cen[:, 0] > W.x0) & (cen[:, 0] < W.x1) & (cen[:, 2] > W.z0) & (cen[:, 2] < W.z1)
    fmat = np.where(inside, 0, 1)

    def uv(p, mm):
        u0 = np.stack([(p[:, 0] - W.x0) / (W.x1 - W.x0), (p[:, 2] - W.z0) / (W.z1 - W.z0)], 1)
        u1 = np.stack([p[:, 0] / TILE_M, p[:, 2] / TILE_M], 1)
        return np.where((mm == 0)[:, None], u0, u1)

    me = make_mesh("terreno", verts, faces, [M["suelo"], M["hierba"]], fmat, uv, nrm)
    add_obj("terreno", me, COL_T)
    cx = np.concatenate([xl[::1], np.arange(W.x0, W.x1 + 1e-6, 1.0), xr])
    cz = np.concatenate([zl, np.arange(W.z0, W.z1 + 1e-6, 1.0), zr])
    CX, CZ = np.meshgrid(cx, cz, indexing="xy")
    cv = np.stack([CX.ravel(), height(CX, CZ).ravel(), CZ.ravel()], 1)
    add_obj("COL_terreno", make_mesh("COL_terreno", cv, grid_faces(len(cx), len(cz), flip=True), smooth=False), COL_T)


def build_water(M):
    if not LEGACY:
        return
    w = W.m["water"] > 0.5
    if not w.any():
        return
    iz, ix = np.nonzero(w)
    xa, xb = W.x0 + ix.min() / PPM - 0.4, W.x0 + (ix.max() + 1) / PPM + 0.4
    za, zb = W.z0 + iz.min() / PPM - 0.4, W.z0 + (iz.max() + 1) / PPM + 0.4
    xb = min(xb, W.x1 + 4)
    verts = np.array([(xa, WATER_Y, za), (xb, WATER_Y, za), (xb, WATER_Y, zb), (xa, WATER_Y, zb)])
    me = make_mesh("agua", verts, np.array([(0, 2, 1), (0, 3, 2)]), [M["agua"]], None, None, np.tile([0, 1, 0], (4, 1)))
    add_obj("agua", me, COL_T)
    print(f"[make_map] agua x {xa:.1f}..{xb:.1f} z {za:.1f}..{zb:.1f}")


def wall_disp(x, y):
    a = (fbm(x / 1.0, y / 3.5, 0, 3) - 0.5) * 1.1
    b = (fbm(x / 2.2, y / 1.4, 1, 3) - 0.5) * 1.0
    c = np.abs(NZ[2](x / 0.6, y / 1.5) - 0.5) * 0.6
    return 0.25 + a + b + c


def wall_geometry(step_x, step_t):
    xs = np.arange(W.cliff_x0 - 2, W.x1 + 8, step_x)
    ts = np.arange(0, 1 + 1e-6, step_t)
    X, T = np.meshgrid(xs, ts, indexing="xy")
    Z = W.cliff_z + 1.0 - T * 5.4
    H = height(X, Z)
    n = normal_of(X, Z)
    ramp = cliff_ramp(X, Z)
    d = wall_disp(X, H) * sstep2(0.03, 0.2, ramp)
    P = np.stack([X, H, Z], -1) + n * d[..., None] + np.array([0, 0.02, 0.0])
    return xs, ts, P.reshape(-1, 3)


def build_wall(M):
    xs, ts, P = wall_geometry(0.25, 0.04)

    def uv(p, mm):
        return np.stack([p[:, 0] / 3.0 + p[:, 2] * 0.17, p[:, 1] / 3.0], 1)

    if LEGACY:
        add_obj("pared_roca", make_mesh("pared_roca", P, grid_faces(len(xs), len(ts), flip=True), [M["roca"]], None, uv), COL_T)
    xs2, ts2, P2 = wall_geometry(1.0, 0.1)
    add_obj("COL_pared", make_mesh("COL_pared", P2, grid_faces(len(xs2), len(ts2), flip=True), smooth=False), COL_T)


def build_rocks(M, rng):
    if not LEGACY:
        return
    tpl = []
    for ch in "abcdefg":
        o = import_glb(os.path.join(TEX, "models", f"d07cliff01{ch}.glb"))[0]
        o.data.materials.clear()
        o.data.materials.append(M["roca"])
        unlink_all(o)
        COL_TPL.objects.link(o)
        vs = np.array([tuple(v.co) for v in o.data.vertices])
        for v in o.data.vertices:
            v.co.x -= (vs[:, 0].min() + vs[:, 0].max()) / 2
            v.co.y -= (vs[:, 1].min() + vs[:, 1].max()) / 2
            v.co.z -= vs[:, 2].min()
        tpl.append(o.data)
    n = 0
    for i in range(26):
        x = rng.uniform(W.cliff_x0 + 0.5, W.x1 - 0.5)
        z = W.cliff_z + rng.uniform(-1.8, 1.4)
        sc = rng.uniform(0.35, 0.75)
        o = bpy.data.objects.new(f"roca_{n:02d}", tpl[int(rng.integers(len(tpl)))])
        COL_T.objects.link(o)
        o.location = B((x, float(height(x, z)) - 0.15 * sc, z))
        o.rotation_euler = (0, 0, rng.uniform(0, 6.283))
        o.scale = (sc, sc, sc * rng.uniform(0.8, 1.15))
        n += 1
    print(f"[make_map] {n} rocas")
# ---------------------------------------------------------------------------------------------------------------
# Casas y objetos (medidos sobre la foto: interseccion rayo-plano)
# ---------------------------------------------------------------------------------------------------------------
def gnd(px, py, half="N", plane=0.0):
    """Pixel de la foto (fila de la captura, 0..624) -> punto de mundo (x, plane, z)."""
    return PR.unproject(float(px), float(py), cam_target(half), plane_y=plane)


def solve_height(base, py, half="N"):
    lo, hi = 0.0, 8.0
    for _ in range(40):
        mid = (lo + hi) / 2
        (p, _) = PR.project(base + np.array([0, mid, 0]), cam_target(half))
        if p[1] > py:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


def box_from_photo(fbl, ftl, ftr, btl, half="N"):
    """Caja a partir de: esquina inferior delantera izq. (suelo), la misma arriba, esquina sup. delantera dcha. y trasera izq."""
    g = gnd(*fbl, half)
    h = solve_height(g, ftl[1], half)
    a = gnd(*ftl, half, plane=h)
    b = gnd(*ftr, half, plane=h)
    c = gnd(*btl, half, plane=h)
    e = b - a
    w = float(np.hypot(e[0], e[2]))
    yaw = math.degrees(math.atan2(e[2] * -1, e[0]))          # yaw del motor: +Z hacia +X; el borde frontal va a lo largo de +X local
    # el eje local X apunta a (cos yaw, -sin yaw) en (x,z) con la convencion x'=x c + z s, z'=-x s + z c
    ex = np.array([e[0], e[2]]) / w
    nz_ = np.array([-ex[1], ex[0]])                           # perpendicular (hacia +z si ex apunta a +x)
    if nz_[1] < 0:
        nz_ = -nz_
    d = float(abs(np.dot(np.array([c[0] - a[0], c[2] - a[2]]), nz_)))
    ctr = np.array([a[0], a[2]]) + ex * w / 2 - nz_ * d / 2
    return dict(x=float(ctr[0]), z=float(ctr[1]), w=w, d=d, h=h, yaw=yaw)


MEASURE = dict(
    casa1=dict(fbl=(150, 377), ftl=(149, 265), ftr=(260, 255), btl=(125, 206)),
    casa2=dict(fbl=(302, 352), ftl=(300, 268), ftr=(442, 240), btl=(258, 210)),
)


class Bld:
    """Constructor de malla con bmesh (coordenadas del motor, ya en Blender al crear vertices)."""

    def __init__(self, name):
        self.name, self.bm, self.mats = name, bmesh.new(), []
        self.uv = self.bm.loops.layers.uv.new("UVMap")

    def mat(self, m):
        if m not in self.mats:
            self.mats.append(m)
        return self.mats.index(m)

    def quad(self, pts, mi, uvs=((0, 0), (1, 0), (1, 1), (0, 1)), ctr=None):
        vs = [self.bm.verts.new(B(p)) for p in pts]
        try:
            f = self.bm.faces.new(vs)
        except ValueError:
            return
        if ctr is not None:     # orientar la normal hacia fuera
            nrm = np.cross(np.array(pts[1]) - pts[0], np.array(pts[2]) - pts[0])
            if np.dot(nrm, np.array(pts[0]) - ctr) < 0:
                f.normal_flip()
        f.material_index = mi
        for lp, uv in zip(f.loops, uvs):
            lp[self.uv].uv = uv

    def box(self, c, size, yaw=0.0, mats=None, tilt=0.0, up=0.0):
        """c = centro de la base (x, y_suelo, z); size=(w,h,d); mats = dict cara->material (front,back,right,left,top,bottom,'all')."""
        w, h, d = size
        s, co = math.sin(math.radians(yaw)), math.cos(math.radians(yaw))
        t, ct = math.sin(math.radians(tilt)), math.cos(math.radians(tilt))

        def P(lx, ly, lz):
            ly2, lz2 = ly * ct - lz * t, ly * t + lz * ct
            return (c[0] + lx * co + lz2 * s, c[1] + ly2 + up, c[2] - lx * s + lz2 * co)

        x0, x1, z0, z1 = -w / 2, w / 2, -d / 2, d / 2
        cen = np.array(P(0, h / 2, 0))
        faces = {"front": [(x0, 0, z1), (x1, 0, z1), (x1, h, z1), (x0, h, z1)],
                 "back": [(x1, 0, z0), (x0, 0, z0), (x0, h, z0), (x1, h, z0)],
                 "right": [(x1, 0, z1), (x1, 0, z0), (x1, h, z0), (x1, h, z1)],
                 "left": [(x0, 0, z0), (x0, 0, z1), (x0, h, z1), (x0, h, z0)],
                 "top": [(x0, h, z1), (x1, h, z1), (x1, h, z0), (x0, h, z0)],
                 "bottom": [(x0, 0, z0), (x1, 0, z0), (x1, 0, z1), (x0, 0, z1)]}
        for k, pts in faces.items():
            m = (mats or {}).get(k, (mats or {}).get("all"))
            if m is None:
                continue
            self.quad([P(*p) for p in pts], self.mat(m), ctr=cen)

    def arch(self, c, r, length, yaw, shell, cap, n=14):
        """Media cupula de eje local Z (abre hacia +Z)."""
        s, co = math.sin(math.radians(yaw)), math.cos(math.radians(yaw))

        def P(lx, ly, lz):
            return (c[0] + lx * co + lz * s, c[1] + ly, c[2] - lx * s + lz * co)

        cen = np.array(P(0, r / 2, length / 2))
        for i in range(n):
            a0, a1 = math.pi * i / n, math.pi * (i + 1) / n
            p0 = (r * math.cos(a0), r * math.sin(a0)); p1 = (r * math.cos(a1), r * math.sin(a1))
            self.quad([P(p0[0], p0[1], 0), P(p1[0], p1[1], 0), P(p1[0], p1[1], length), P(p0[0], p0[1], length)], self.mat(shell),
                      uvs=((i / n, 0), ((i + 1) / n, 0), ((i + 1) / n, 1), (i / n, 1)), ctr=cen if False else None)
            self.quad([P(0, 0, length * 0.3), P(p1[0] * 0.98, p1[1] * 0.98, length * 0.3), P(p0[0] * 0.98, p0[1] * 0.98, length * 0.3)] + [P(0, 0, length * 0.3)][:0], self.mat(cap)) if False else None
        # tapa oscura al fondo (visible a traves de la boca)
        for i in range(n):
            a0, a1 = math.pi * i / n, math.pi * (i + 1) / n
            self.quad([P(0, 0, length * 0.25), P(r * 0.97 * math.cos(a0), r * 0.97 * math.sin(a0), length * 0.25),
                       P(r * 0.97 * math.cos(a1), r * 0.97 * math.sin(a1), length * 0.25), P(0, 0.001, length * 0.25)], self.mat(cap))

    def to_object(self, col, name=None):
        me = bpy.data.meshes.new(name or self.name)
        self.bm.to_mesh(me)
        self.bm.free()
        for m in self.mats:
            me.materials.append(m)
        me.shade_flat()
        return add_obj(name or self.name, me, col)


GLYPH = {"I": ["11111", "00100", "00100", "00100", "00100", "00100", "11111"], "M": ["10001", "11011", "10101", "10101", "10001", "10001", "10001"],
         "B": ["11110", "10001", "10001", "11110", "10001", "10001", "11110"], "A": ["01110", "10001", "10001", "11111", "10001", "10001", "10001"]}


def noisy(n, base, amp, seed, scale=6):
    z = np.asarray(base, np.float32)[None, None] * np.ones((n, n, 1), np.float32)
    y, x = np.meshgrid(np.arange(n) / n, np.arange(n) / n, indexing="ij")
    k = (NZ[(seed) % 6](x * scale * 3 + seed, y * scale * 3) - 0.5) * amp + (NZ[(seed + 1) % 6](x * 60, y * 60) - 0.5) * amp * 0.5
    return z * (1 + k[..., None])


def tex_img(name, arr, srgb=True):
    a = np.concatenate([np.clip(arr, 0, 1), np.ones(arr.shape[:2] + (1,), np.float32)], -1)
    return new_img(name, a, srgb)


def line_mask(n, p0, p1, width):
    y, x = np.meshgrid((np.arange(n) + .5) / n, (np.arange(n) + .5) / n, indexing="ij")
    vx, vy = p1[0] - p0[0], p1[1] - p0[1]
    t = np.clip(((x - p0[0]) * vx + (y - p0[1]) * vy) / (vx * vx + vy * vy), 0, 1)
    return np.hypot(x - (p0[0] + t * vx), y - (p0[1] + t * vy)) < width


def rect_mask(n, u0, v0, u1, v1):
    y, x = np.meshgrid((np.arange(n) + .5) / n, (np.arange(n) + .5) / n, indexing="ij")
    return (x >= u0) & (x <= u1) & (y >= v0) & (y <= v1)


def prop_materials():
    n = 512
    M = {}
    blk = noisy(n, (0.075, 0.07, 0.065), 0.5, 1)
    side = blk.copy()
    for p0, p1 in (((0.04, 0.04), (0.96, 0.96)), ((0.04, 0.96), (0.96, 0.04))):
        side[line_mask(n, p0, p1, 0.028)] = (0.16, 0.14, 0.12)
    side[rect_mask(n, 0, 0, 1, 0.03) | rect_mask(n, 0, 0.97, 1, 1) | rect_mask(n, 0, 0, 0.03, 1) | rect_mask(n, 0.97, 0, 1, 1)] = (0.17, 0.15, 0.13)
    front = side.copy()
    front[rect_mask(n, 0.30, 0.04, 0.80, 0.62)] = (0.012, 0.012, 0.012)          # puerta abierta oscura
    front[rect_mask(n, 0.28, 0.02, 0.82, 0.64) & ~rect_mask(n, 0.31, 0.05, 0.79, 0.61)] = (0.2, 0.18, 0.15)
    front[rect_mask(n, 0.08, 0.68, 0.92, 0.84)] = (0.11, 0.1, 0.09)                # rotulo
    x = 0.12
    for ch in "I M BA":
        if ch == " ":
            x += 0.05
            continue
        for r, row in enumerate(GLYPH[ch]):
            for c, bit in enumerate(row):
                if bit == "1":
                    front[rect_mask(n, x + c * 0.022, 0.70 + (6 - r) * 0.018, x + c * 0.022 + 0.021, 0.70 + (6 - r) * 0.018 + 0.017)] = (0.85, 0.5, 0.08)
        x += 0.122
    M["negro_lado"] = make_mat("casa1_lado", base=tex_img("casa1_lado", side), rough=0.6, metal=0.4)
    M["negro_frente"] = make_mat("casa1_frente", base=tex_img("casa1_frente", front), rough=0.6, metal=0.4)
    M["negro_techo"] = make_mat("casa1_techo", base=tex_img("casa1_techo", side), rough=0.6, metal=0.4)
    bei = noisy(n, (0.50, 0.40, 0.26), 0.35, 2)
    top = bei.copy()
    for p0, p1 in (((0.0, 0.1), (1.0, 0.9)), ((0.0, 0.9), (1.0, 0.1))):
        top[line_mask(n, p0, p1, 0.035)] = (0.62, 0.36, 0.15)
    top[rect_mask(n, 0.0, 0.46, 1.0, 0.54)] = (0.62, 0.36, 0.15)
    frontb = bei.copy()
    frontb[rect_mask(n, 0.0, 0.0, 0.05, 1)] = (0.14, 0.12, 0.1)
    frontb[rect_mask(n, 0.0, 0.55, 1.0, 0.62)] = (0.6, 0.35, 0.14)
    sideb = bei * 0.45
    M["beige_top"] = make_mat("casa2_techo", base=tex_img("casa2_techo", top), rough=0.9)
    M["beige_front"] = make_mat("casa2_frente", base=tex_img("casa2_frente", frontb), rough=0.9)
    M["beige_side"] = make_mat("casa2_lado", base=tex_img("casa2_lado", sideb), rough=0.9)
    sh = noisy(n, (0.52, 0.42, 0.28), 0.3, 3)
    sh[rect_mask(n, 0.0, 0.78, 1.0, 1.0)] = (0.45, 0.72, 0.38)
    M["cupula"] = make_mat("cobertizo", base=tex_img("cobertizo", sh), rough=0.8)
    aw = noisy(n, (0.34, 0.34, 0.35), 0.5, 4, 25)
    M["toldo"] = make_mat("toldo", base=tex_img("toldo", aw), rough=0.85)
    M["negro"] = make_mat("negro", color=(0.004, 0.004, 0.004, 1), rough=0.9)
    M["metal_negro"] = make_mat("metal_negro", color=(0.012, 0.012, 0.012, 1), rough=0.5, metal=0.6)
    conc = noisy(n, (0.42, 0.42, 0.40), 0.4, 5)
    M["hormigon"] = make_mat("hormigon", base=tex_img("hormigon", conc), rough=0.95)
    sol = np.ones((n, n, 3), np.float32) * np.array([0.09, 0.10, 0.12], np.float32)
    for i in range(1, 8):
        sol[rect_mask(n, i / 8 - 0.004, 0.08, i / 8 + 0.004, 0.92)] = (0.22, 0.24, 0.27)
    sol[rect_mask(n, 0.08, 0.08, 0.92, 0.92) == False] = (0.62, 0.2, 0.16)
    sol[rect_mask(n, 0.0, 0.0, 1.0, 0.025) | rect_mask(n, 0.0, 0.975, 1.0, 1.0) | rect_mask(n, 0.0, 0.0, 0.015, 1.0) | rect_mask(n, 0.985, 0.0, 1.0, 1.0)] = (0.85, 0.8, 0.78)
    M["solar"] = make_mat("panel_solar", base=tex_img("panel_solar", sol), rough=0.35, metal=0.2)
    M["rojo"] = make_mat("rojo_bano", color=(0.30, 0.04, 0.03, 1), rough=0.7)
    M["poste"] = make_mat("poste_bano", color=(0.5, 0.5, 0.47, 1), rough=0.8)
    M["blanco"] = make_mat("porcelana", color=(0.75, 0.78, 0.78, 1), rough=0.25)
    M["azul"] = make_mat("azul_valla", color=(0.02, 0.1, 0.28, 1), rough=0.5, metal=0.5)
    M["marron"] = make_mat("marron_saco", color=(0.17, 0.08, 0.03, 1), rough=0.95)
    soil = noisy(n, (0.42, 0.22, 0.10), 0.5, 3)
    M["tierra"] = make_mat("tierra_jardinera", base=tex_img("tierra_jardinera", soil), rough=0.98)
    M["gris"] = make_mat("puerta_gris", color=(0.12, 0.13, 0.14, 1), rough=0.5, metal=0.6)
    return M


def build_props(M):
    P = prop_materials()
    b = Bld("casas")
    cols = []
    info = {}
    for nm, ms in MEASURE.items():
        info[nm] = box_from_photo(**ms)
        print(f"[make_map] {nm}: {info[nm]}")
    c1, c2 = info["casa1"], info["casa2"]
    # casa 1: caja negra (frente con puerta y rotulo)
    b.box((c1["x"], 0, c1["z"]), (c1["w"], c1["h"], c1["d"]), c1["yaw"],
          {"front": P["negro_frente"], "back": P["negro_lado"], "right": P["negro_lado"], "left": P["negro_lado"], "top": P["negro_techo"]})
    cols.append(("COL_casa1", (c1["x"], 0, c1["z"]), (c1["w"], c1["h"], c1["d"]), c1["yaw"]))
    # casa 2: caja beige con esquinas de metal, antena y cobertizo
    b.box((c2["x"], 0, c2["z"]), (c2["w"], c2["h"], c2["d"]), c2["yaw"],
          {"front": P["beige_front"], "back": P["beige_side"], "right": P["beige_side"], "left": P["beige_side"], "top": P["beige_top"]})
    cols.append(("COL_casa2", (c2["x"], 0, c2["z"]), (c2["w"], c2["h"], c2["d"]), c2["yaw"]))
    s, co = math.sin(math.radians(c2["yaw"])), math.cos(math.radians(c2["yaw"]))

    def loc(lx, lz, house):
        return (house["x"] + lx * math.cos(math.radians(house["yaw"])) + lz * math.sin(math.radians(house["yaw"])), house["z"] - lx * math.sin(math.radians(house["yaw"])) + lz * math.cos(math.radians(house["yaw"])))

    for sx in (-1, 1):
        for sz in (-1, 1):
            x, z = loc(sx * (c2["w"] / 2 - 0.05), sz * (c2["d"] / 2 - 0.05), c2)
            b.box((x, c2["h"] - 0.02, z), (0.16, 0.12, 0.16), c2["yaw"], {"all": P["metal_negro"]})
            x, z = loc(sx * (c2["w"] / 2 - 0.05), sz * (c2["d"] / 2 - 0.05), c2)
            b.box((x, 0, z), (0.12, c2["h"], 0.12), c2["yaw"], {"all": P["metal_negro"]}) if sz > 0 else None
    # antena de TV: mastil + travesanos (azules) + dos lazos amarillos
    ax, az = loc(-c2["w"] * 0.2, -c2["d"] * 0.1, c2)
    b.box((ax, c2["h"], az), (0.03, 0.9, 0.03), c2["yaw"], {"all": P["azul"]})
    for k, (yy, ww) in enumerate(((0.55, 0.7), (0.72, 0.55), (0.88, 0.4))):
        b.box((ax, c2["h"] + yy, az), (ww, 0.02, 0.03), c2["yaw"] + 20 * (k - 1), {"all": P["azul"]})
    b.box((ax - 0.1, c2["h"] + 0.8, az), (0.3, 0.03, 0.02), c2["yaw"] + 20, {"all": P["marron"]})
    # cobertizo semicircular delante de la casa 2 (a la derecha del frente) con borde verde y toldo
    cx_, cz_ = loc(c2["w"] * 0.12, c2["d"] / 2 + 0.05, c2)
    b.arch((cx_, 0, cz_), min(c2["w"] * 0.36, c2["h"] * 0.9), 1.1, c2["yaw"], P["cupula"], P["negro"])
    ox, oz = loc(c2["w"] * 0.12, c2["d"] / 2 + 1.0, c2)
    b.box((ox, c2["h"] * 0.55, oz), (c2["w"] * 0.55, 0.05, 0.9), c2["yaw"], {"top": P["toldo"], "bottom": P["toldo"], "front": P["toldo"], "back": P["toldo"], "right": P["toldo"], "left": P["toldo"]}, tilt=20)
    cols.append(("COL_cobertizo", (cx_, 0, cz_), (c2["w"] * 0.5, c2["h"] * 0.6, 1.1), c2["yaw"]))
    # tuberia gris pegada al lateral izquierdo de la casa 2
    px_, pz_ = loc(-c2["w"] / 2 - 0.05, c2["d"] * 0.3, c2)
    b.box((px_, 0, pz_), (0.12, c2["h"] * 0.75, 0.12), c2["yaw"], {"all": P["poste"]})
    # losa negra delante de la casa 1
    g = [gnd(*p) for p in ((192, 377), (248, 372), (246, 418), (187, 417))]
    ctr = sum(g) / 4
    ex = g[1] - g[0]
    b.box((float(ctr[0]), 0, float(ctr[2])), (float(np.hypot(ex[0], ex[2])), 0.07, float(np.hypot(*(g[3] - g[0])[[0, 2]]))), math.degrees(math.atan2(-ex[2], ex[0])), {"all": P["negro"]})
    # vallas azules (marcos) junto a la casa 2
    for (u, v, rot) in ((283, 372, 10), (303, 392, -20), (272, 355, 70)):
        q = gnd(u, v)
        for dx in (-0.14, 0.14):
            b.box((float(q[0]) + dx, 0, float(q[2])), (0.03, 0.34, 0.03), rot, {"all": P["azul"]})
        b.box((float(q[0]), 0.28, float(q[2])), (0.34, 0.03, 0.03), rot, {"all": P["azul"]})
    # saco marron
    q = gnd(262, 374)
    b.box((float(q[0]), 0, float(q[2])), (0.22, 0.14, 0.2), 30, {"all": P["marron"]})
    # jardineras en la orilla del estanque (3, en diagonal)
    for (u, v) in ((437, 170), (477, 192), (525, 207)):
        q = gnd(u, v, plane=0.2)
        b.box((float(q[0]), 0, float(q[2])), (0.95, 0.26, 0.95), 28, {"all": P["metal_negro"], "top": P["tierra"]})
        cols.append((f"COL_jardinera_{u}", (float(q[0]), 0, float(q[2])), (0.95, 0.26, 0.95), 28))
    # puerta de metal en el borde del acantilado
    q = gnd(718, 70)
    b.box((float(q[0]), 0, W.cliff_z - 0.35), (0.9, 1.7, 0.2), 0, {"all": P["gris"]})
    # bano: 4 postes, tejado solar con borde rojo/blanco, suelo de hormigon e inodoro
    g0, g1 = gnd(22, 405), gnd(135, 397)
    hb = solve_height(g0, 335)
    ex = g1 - g0
    wb = float(np.hypot(ex[0], ex[2]))
    yawb = math.degrees(math.atan2(-ex[2], ex[0]))
    nrm = np.array([-(-ex[2]), -ex[0]]) if False else None
    ux = np.array([ex[0], ex[2]]) / wb
    nb = np.array([-ux[1], ux[0]])
    if nb[1] < 0:
        nb = -nb
    db = float(np.dot(np.array([gnd(120, 235, plane=hb)[0] - gnd(131, 302, plane=hb)[0], gnd(120, 235, plane=hb)[2] - gnd(131, 302, plane=hb)[2]]), nb))
    db = abs(db)
    cb = (np.array([g0[0], g0[2]]) + ux * wb / 2 - nb * db / 2)
    bx, bz = float(cb[0]), float(cb[1])
    print(f"[make_map] bano: x={bx:.2f} z={bz:.2f} w={wb:.2f} d={db:.2f} h={hb:.2f} yaw={yawb:.1f}")
    b.box((bx, 0, bz), (wb + 0.1, 0.05, db + 0.1), yawb, {"top": P["hormigon"], "front": P["hormigon"], "back": P["hormigon"], "right": P["hormigon"], "left": P["hormigon"]})
    yw = math.radians(yawb)
    for sx in (-1, 1):
        for sz in (-1, 1):
            x = bx + sx * (wb / 2 - 0.08) * math.cos(yw) + sz * (db / 2 - 0.08) * math.sin(yw)
            z = bz - sx * (wb / 2 - 0.08) * math.sin(yw) + sz * (db / 2 - 0.08) * math.cos(yw)
            b.box((x, 0.05, z), (0.12, hb, 0.12), yawb, {"all": P["poste"]})
            cols.append((f"COL_poste_{sx}_{sz}", (x, 0, z), (0.14, hb, 0.14), yawb))
    b.box((bx, hb, bz), (wb + 0.35, 0.13, db + 0.35), yawb, {"top": P["solar"], "front": P["rojo"], "back": P["rojo"], "right": P["rojo"], "left": P["rojo"], "bottom": P["rojo"]})
    tx = bx - 0.1 * math.sin(yw)
    tz = bz - 0.1 * math.cos(yw)
    b.box((bx, 0.05, bz - 0.0), (0.38, 0.26, 0.5), yawb, {"all": P["blanco"]})
    b.box((bx, 0.31, bz - 0.0), (0.42, 0.08, 0.34), yawb, {"all": P["blanco"]})
    b.box((bx + 0.0, 0.05, bz - 0.35 * math.cos(yw)), (0.36, 0.55, 0.14), yawb, {"all": P["blanco"]})
    o = b.to_object(COL_P, "casas")
    for (name, c, size, yaw) in cols:
        bc = Bld(name)
        bc.box(c, size, yaw, {"all": 0})
        bc.mats = []
        me = bpy.data.meshes.new(name)
        bc.bm.to_mesh(me)
        bc.bm.free()
        add_obj(name, me, COL_P)
    return info
# ---------------------------------------------------------------------------------------------------------------
# Bosque: arboles = discos sobre la mascara de arboles de la foto (+ anillo de relleno fuera de la zona visible)
# ---------------------------------------------------------------------------------------------------------------
def erode(a):
    p = np.pad(a, 1)
    return a & p[:-2, 1:-1] & p[2:, 1:-1] & p[1:-1, :-2] & p[1:-1, 2:] & p[:-2, :-2] & p[2:, 2:] & p[:-2, 2:] & p[2:, :-2]


def photo_tree_discs(minr_px=18, rcap=46):
    out = []
    K = 5
    for h in "NS":
        m = W.photo.cls[h]["tree"].copy()
        if h == "S":
            m[:70] = False
        else:
            m[170:410, 110:460] = False      # casas y cobertizo (el borde verde del cobertizo no es un arbol)
        m = m[:PR.HN // K * K, :PR.W // K * K]
        small = m.reshape(m.shape[0] // K, K, m.shape[1] // K, K).mean((1, 3)) > 0.6
        D = np.zeros(small.shape, np.int32)
        cur = small
        while cur.any():
            D += cur
            cur = erode(cur)
        yy, xx = np.mgrid[:D.shape[0], :D.shape[1]]
        while True:
            i = int(D.argmax())
            r = int(D.flat[i])
            if r * K < minr_px:
                break
            cy, cx = divmod(i, D.shape[1])
            re = min(r, rcap // K)
            out.append((h, cx * K + K / 2, cy * K + K / 2, re * K))
            D[(yy - cy) ** 2 + (xx - cx) ** 2 < (0.95 * re) ** 2] = 0
    return out


def build_forest(T, bush, rng):
    # copa de referencia (arbol A, malla 'cerca'): semiancho y centro en altura
    me = T["A"][0]
    zs = np.array([v.co.z for v in me.vertices])
    xs_ = np.array([v.co.x for v in me.vertices])
    cz, half = float((zs.min() + zs.max()) / 2) * 0.82, float((xs_.max() - xs_.min()) / 2) * 0.62
    trunks = []
    k = 0
    discs = photo_tree_discs()
    for (h, u, v, rpx) in discs:
        s = 0.4
        for _ in range(4):
            P0 = gnd(u, v, h, plane=s * cz)
            P1 = gnd(u + rpx, v, h, plane=s * cz)
            s = float(np.clip(abs(P1[0] - P0[0]) / half, 0.15, 1.0))
        P0 = gnd(u, v, h, plane=s * cz)
        if s > 0.6 or s < 0.2:
            print(f"[make_map] disco {h} u={u:.0f} v={v:.0f} r={rpx:.0f} -> s={s:.2f} pos=({P0[0]:.1f},{P0[2]:.1f})")
        key = "ABC"[int(rng.choice(3, p=[0.4, 0.3, 0.3]))]
        o = bpy.data.objects.new(f"arbol_{k:03d}", T[key][0])
        COL_F.objects.link(o)
        y = float(height(P0[0], P0[2])) - 0.05
        o.location = B((float(P0[0]), y, float(P0[2])))
        o.rotation_euler = (0, 0, rng.uniform(0, 6.283))
        o.scale = (s, s, s * rng.uniform(0.9, 1.1))
        trunks.append((float(P0[0]), y, float(P0[2]), 0.4 * s))
        k += 1
    n_photo = k
    # anillo exterior (no visible en la foto): LOD medio/lejano
    n_out = 0
    pts = []
    for _ in range(9000):
        x = rng.uniform(W.x0 - 30, W.x1 + 30)
        z = rng.uniform(W.z0 - 30, W.z1 + 30)
        d = float(outside_d(x, z))
        if d < 0.5 or d > 30:
            continue
        vis = False
        for hh in "NS":      # no poner arboles de relleno donde las camaras de la foto ya ven los de la mascara
            (pp, zc), = [PR.project(np.array([[x, 1.5, z]]), cam_target(hh))]
            if zc[0] > 0 and -260 < pp[0, 0] < PR.W + 260 and -260 < pp[0, 1] < PR.HN + 260:
                vis = True
        if vis:
            continue
        if any((x - px) ** 2 + (z - pz) ** 2 < 8.5 for (px, pz) in pts):
            continue
        pts.append((x, z))
        if len(pts) >= 230:
            break
    for (x, z) in pts:
        d = float(outside_d(x, z))
        key = "ABC"[int(rng.integers(3))]
        lod = 1 if d < 9 else 2
        o = bpy.data.objects.new(f"arbol_{k:03d}", T[key][lod])
        COL_F.objects.link(o)
        s = rng.uniform(0.35, 0.6)
        o.location = B((x, float(height(x, z)) - 0.05, z))
        o.rotation_euler = (0, 0, rng.uniform(0, 6.283))
        o.scale = (s, s, s * rng.uniform(0.9, 1.1))
        k += 1
        n_out += 1
    verts, faces = [], []
    for (x, y, z, r) in trunks:
        b0 = len(verts)
        for hh in (0.0, 1.6):
            for i in range(6):
                a = i * math.pi / 3
                verts.append((x + r * math.cos(a), y + hh, z + r * math.sin(a)))
        for i in range(6):
            j = (i + 1) % 6
            faces += [(b0 + i, b0 + j, b0 + 6 + i), (b0 + j, b0 + 6 + j, b0 + 6 + i)]
        faces += [(b0 + 6, b0 + 7, b0 + 8), (b0 + 6, b0 + 8, b0 + 9), (b0 + 6, b0 + 9, b0 + 10), (b0 + 6, b0 + 10, b0 + 11)]
    if verts:
        add_obj("COL_troncos", make_mesh("COL_troncos", verts, faces, smooth=False), COL_F)
    print(f"[make_map] arboles: {n_photo} de la foto (LOD cerca) + {n_out} anillo exterior")


# ---------------------------------------------------------------------------------------------------------------
# .dmap (solo referencias: los GLB con texturas viven fuera del repo)
# ---------------------------------------------------------------------------------------------------------------
def write_dmap():
    """El .dmap es FICHERO FUENTE (a mano + build_map.py/dmap_merge.py): aqui solo se crea el esqueleto si no existe (o init_dmap=1) y,
    si existe, se actualizan las lineas de camara de la cabecera con photo_ref.CAM. Nunca se reescribe entero (borraria las entidades
    de los objetos nuevos)."""
    import re
    camline = "camera " + PR.CAM_N_ARG.replace(",", " ")
    comment = "# Camaras de la foto (render_map --size 751x625): NORTE  --cam %s   SUR  --cam %s" % (PR.CAM_N_ARG, PR.CAM_S_ARG)
    if os.path.exists(DMAP) and ARGS.get("init_dmap", "0") != "1":
        t = open(DMAP).read()
        t = re.sub(r"^# Camaras de la foto[^\n]*$", comment, t, flags=re.M)
        t = re.sub(r"^camera [^\n]*$", camline, t, count=1, flags=re.M)
        open(DMAP, "w").write(t)
        print(f"[make_map] dmap existente conservado (solo camara actualizada): {DMAP}")
        return
    rel = os.path.relpath(OUT, os.path.dirname(DMAP))
    L = ["dmap 1", "name claro_completo",
         "# Esqueleto de tools/blender/make_map.py (init_dmap=1). Fichero fuente: las entidades de los objetos las fusiona build_map.py.",
         f"# GLB FUERA del repo en {rel} (relativa a este .dmap).",
         comment, camline,
         "sky 0.45 0.62 0.85",
         "fog 0.62 0.74 0.84 60 220 0.0015",
         "sun 0.45 0.85 0.35 1.0",
         "ambient 0.62 0.70 0.78 0.34 0.32 0.26", "# look foto: exposicion saturacion contraste bloom", "look 0.27 0.8 1.0 0.25", ""]
    names = (("terreno", "claro_terreno"), ("casas", "claro_casas"), ("bosque", "claro_bosque")) if LEGACY else (("terreno", "claro_terreno"),)
    for nme, f in names:
        L += [f"entity {nme} model {rel}/{f}.glb", "  pos 0 0 0", "  prop collide col", ""]
    L += ["entity inicio spawn", "  pos 0 0.05 -8", ""]
    os.makedirs(os.path.dirname(DMAP), exist_ok=True)
    with open(DMAP, "w") as f:
        f.write("\n".join(L))
    print(f"[make_map] dmap (esqueleto) -> {DMAP}")


if __name__ == "__main__":
    rng = np.random.default_rng(SEED)
    init_world()
    if ONLY in ("", "dmap"):
        write_dmap()
    if ONLY in ("", "terrain"):
        M = build_materials()
        build_terrain(M)
        build_water(M)
        build_wall(M)
        build_rocks(M, rng)
        export(COL_T, "claro_terreno.glb")
    if ONLY in ("", "props") and LEGACY:
        build_props(None)
        export(COL_P, "claro_casas.glb")
    if ONLY in ("", "forest") and LEGACY:
        LEAF = leaf_variants()
        T, bush = tree_templates(LEAF)
        build_forest(T, bush, np.random.default_rng(SEED + 1))
        export(COL_F, "claro_bosque.glb", mask=("hoja_",))
    elif ONLY in ("props", "forest") and not LEGACY:
        print("[make_map] props/forest: obsoletos (casas = obj_*.py, arboles = obj_arboles.py); usa legacy=1 para el modelo antiguo")
