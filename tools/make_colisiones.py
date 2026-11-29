"""Colisiones extra del claro (invisibles, nodos COL_*), en coordenadas de MUNDO segun el .dmap actual:
  - losa (tablon negro delante de la caseta): bloque alto, el personaje no pasa.
  - bano: bloque solido; solo el Digimon (que no usa colision) puede entrar.
  - vallas: columnas de 1,6 m sobre la huella de la malla de las vallas (+1 celda): no se atraviesan ni se saltan.
  - saco: bloque pequeno.
Salida: /home/deck/DSTS-textures/maps/obj/colisiones.glb  (entidad `colisiones` en el .dmap).
Uso: python3 tools/make_colisiones.py"""
import re, numpy as np, trimesh
from trimesh.transformations import quaternion_matrix
DMAP = "/home/deck/DSTS-engine/crates/world/examples/maps/claro_completo.dmap"
OBJ = "/home/deck/DSTS-textures/maps/obj/"
ent = {}; cur = None
for l in open(DMAP):
    m = re.match(r"entity (\S+)", l)
    if m: cur = m.group(1); ent[cur] = {"pos": (0, 0, 0), "rot": (0, 0, 0, 1), "scale": (1, 1, 1)}
    elif cur and l.strip().startswith(("pos ", "rot ", "scale ")):
        k, *v = l.split(); ent[cur][k] = tuple(map(float, v))
def world(name):
    e = ent[name]; M = np.eye(4); q = e["rot"]
    R = quaternion_matrix([q[3], q[0], q[1], q[2]])          # trimesh: w x y z
    S = np.diag(list(e["scale"]) + [1]); T = np.eye(4); T[:3, 3] = e["pos"]
    return T @ R @ S
def load(name):
    s = trimesh.load(OBJ + name + ".glb"); return trimesh.util.concatenate([g for k, g in s.geometry.items() if not k.startswith("COL")])
sc = trimesh.Scene(); n = 0
def add(mesh, nm):
    global n; sc.add_geometry(mesh, node_name=nm, geom_name=nm); n += 1
def box_from_local(mesh, name, h):
    """Caja alineada al objeto (huella local XZ de `mesh`, altura h local), llevada al mundo."""
    lo, hi = mesh.bounds; b = trimesh.creation.box(extents=(hi[0]-lo[0], h, hi[2]-lo[2]))
    b.apply_translation(((hi[0]+lo[0])/2, h/2, (hi[2]+lo[2])/2)); b.apply_transform(world(name)); return b
k = ent["losa"]["scale"][0]
add(box_from_local(load("losa"), "losa", 1.8 / k), "COL_losa_bloque")
add(box_from_local(load("bano"), "bano", 1.9 / k), "COL_bano_solido")
add(box_from_local(load("saco"), "saco", 0.5 / k), "COL_saco")
# vallas: huella por muestreo de superficie
v = load("vallas"); pts, _ = trimesh.sample.sample_surface(v, 60000); C = 0.08
cells = {(int(np.floor(x / C)), int(np.floor(z / C))) for x, y, z in pts}
cells |= {(i + a, j + b) for i, j in list(cells) for a in (-1, 0, 1) for b in (-1, 0, 1)}
boxes = []
for i, j in cells:
    b = trimesh.creation.box(extents=(C, 1.6 / k, C)); b.apply_translation(((i + .5) * C, 0.8 / k, (j + .5) * C)); boxes.append(b)
fence = trimesh.util.concatenate(boxes); fence.apply_transform(world("vallas")); add(fence, "COL_vallas")
sc.export(OBJ + "colisiones.glb"); print("colisiones.glb:", n, "nodos;", len(cells), "celdas de valla")
