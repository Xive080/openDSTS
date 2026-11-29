"""Bosque de fondo tras las casas (sustituye a la pared marrón del acantilado): reutiliza las plantillas `arbol_N_medio` de
claro_bosque.glb, las coloca en rejilla con ruido sobre la ladera (altura por rayo contra claro_terreno.glb) y las exporta a
maps/obj/bosque_fondo.glb (mallas compartidas entre instancias).
  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures org.blender.Blender -b -P obj_bosque_fondo.py -- [seed=3]"""
import bpy, math, random, sys
from mathutils import Vector, Matrix
A = dict(a.split("=") for a in sys.argv[sys.argv.index("--") + 1:] if "=" in a) if "--" in sys.argv else {}
T = "/home/deck/DSTS-textures/maps/"
rng = random.Random(int(A.get("seed", 3)))
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=T + "claro_terreno.glb")
ter = [o for o in bpy.data.objects if o.type == "MESH" and o.name.startswith("terreno")]
for o in bpy.data.objects:
    if o.type == "MESH" and o not in ter: o.hide_viewport = False
before = set(bpy.data.objects)
bpy.ops.import_scene.gltf(filepath=T + "claro_bosque.glb")
new = [o for o in bpy.data.objects if o not in before and o.type == "MESH"]
tmpl = {m.name: m for m in bpy.data.meshes if m.name.endswith("_medio")}
print("PLANTILLAS", sorted(tmpl))
for o in new: o.hide_set(True); o.hide_render = True
for o in ter: o.hide_set(False)
dg = bpy.context.evaluated_depsgraph_get()
def ground(x, y):
    for o in ter:
        mw = o.matrix_world; inv = mw.inverted()
        ok, loc, nrm, idx = o.ray_cast(inv @ Vector((x, y, 80)), Vector((0, 0, -1)))
        if ok: return (mw @ loc).z
    return None
col = bpy.data.collections.new("fondo"); bpy.context.scene.collection.children.link(col)
keys = sorted(tmpl); placed = 0
X0, X1, Z0, Z1, S = -30.0, 34.0, -24.0, -62.0, 3.0   # gltf x, z; Blender y = -z
x = X0
while x < X1:
    z = Z0
    while z > Z1:
        px, pz = x + rng.uniform(-1.2, 1.2), z + rng.uniform(-1.2, 1.2)
        if not (4.0 < px < 14.0 and pz > -27.0):       # no sobre el estanque
            h = ground(px, -pz)
            if h is not None:
                k = rng.choice(keys); sc = rng.uniform(2.2, 3.6) * (1.0 + 0.25 * min(1.0, (-pz - 24) / 30))
                rot = rng.uniform(0, 6.283)
                M = Matrix.Translation((px, -pz, h - 0.1)) @ Matrix.Rotation(rot, 4, "Z") @ Matrix.Scale(sc, 4)
                o = bpy.data.objects.new(f"fondo_{placed}_{k}", tmpl[k]); o.matrix_world = M; col.objects.link(o)
                placed += 1
        z -= S
    x += S
print("ARBOLES", placed)
bpy.ops.object.select_all(action="DESELECT")
for o in col.objects: o.select_set(True)
bpy.ops.export_scene.gltf(filepath=T + "obj/bosque_fondo.glb", export_format="GLB", use_selection=True, export_yup=True, export_apply=False)
print("EXPORTADO")
