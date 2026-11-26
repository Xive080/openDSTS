"""Las 3 jardineras flotantes del estanque: marco negro con tachuelas en la base y tierra marron irregular.
Replica de la foto (captura N, px 405..565 x 145..235). Salida: <out>/jardinera.glb (una pieza, origen centro de la base);
se colocan 3 entidades (jardinera_1..3) con la posicion/giro medidos en la foto."""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_lib import *  # noqa

N = TEXN
W, D, H = 0.96, 0.90, 0.26     # exterior (x, z, altura)
WALL = 0.085


def tex_frame(name):
    n = N
    g = fnoise(n, 0.35, 41)
    m = fnoise(n, 1.6, 42)
    yy, xx = np.meshgrid((np.arange(n) + .5) / n, (np.arange(n) + .5) / n, indexing="ij")
    grain = np.sin(xx * 140 + 3.0 * fnoise(n, 1.2, 43)) * 0.5 + 0.5          # veta de madera/chapa a lo largo de x
    col = np.broadcast_to(rgb(36, 32, 28), (n, n, 3)).copy() * (1 + 0.10 * g[..., None] + 0.25 * m[..., None] + 0.12 * (grain[..., None] - 0.5))
    wear = sstep(1.8, 2.6, fnoise(n, 0.7, 44))
    col = mix(col, rgb(88, 76, 62), wear * 0.55)
    rust = sstep(1.7, 2.4, fnoise(n, 1.2, 45))
    col = mix(col, rgb(84, 50, 28), rust * 0.5)
    return pbr(name, col, np.clip(0.7 - 0.2 * wear, 0.3, 1), 0.0, 0.1 * g + 0.08 * grain - 0.15 * wear, 2.0, alb_res=1024, nrm_res=1024)


def tex_soil(name):
    n = N
    g = fnoise(n, 0.3, 51)
    m = fnoise(n, 1.4, 52)
    col = np.broadcast_to(rgb(98, 58, 28), (n, n, 3)).copy() * (1 + 0.12 * g[..., None] + 0.28 * m[..., None])
    clod = sstep(1.0, 2.0, fnoise(n, 1.1, 53))
    col = mix(col, rgb(66, 40, 22), clod * 0.5)
    dust = sstep(1.6, 2.6, fnoise(n, 1.3, 54))
    col = mix(col, rgb(138, 92, 58), dust * 0.4)
    peb = speckle(n, 55, 0.0006, 2)
    col = mix(col, rgb(120, 112, 100), peb * 0.7)
    return pbr(name, col, 0.96, 0.0, 0.35 * g + 0.5 * clod + 0.2 * m, 3.0, alb_res=1024, nrm_res=1024)


def build():
    reset()
    MF = tex_frame("jardinera_marco")
    MS = tex_soil("jardinera_tierra")
    MT = flat_mat("jardinera_tachuela", (0.075, 0.07, 0.065), 0.55, 0.25)
    b = Bld("jardinera", seed=6)
    iw, idp = W - 2 * WALL, D - 2 * WALL
    # 4 tablas del marco (esquinas solapadas) y suelo
    b.box((0, 0, -D / 2 + WALL / 2), (W, H, WALL), MF, bevel=0.012, seg=2, tile=0.8)
    b.box((0, 0, D / 2 - WALL / 2), (W, H, WALL), MF, bevel=0.012, seg=2, tile=0.8)
    b.box((-W / 2 + WALL / 2, 0, 0), (WALL, H, idp), MF, bevel=0.012, seg=2, tile=0.8)
    b.box((W / 2 - WALL / 2, 0, 0), (WALL, H, idp), MF, bevel=0.012, seg=2, tile=0.8)
    # tierra: malla de alturas con terrones, algo por debajo del borde
    nzn = fnoise(128, 1.3, 9)

    def hf(x, z):
        i = int((x / iw + 0.5) * 127) % 128
        j = int((z / idp + 0.5) * 127) % 128
        edge = min(abs(x) - iw / 2, 0) * 0 + 0
        return 0.17 + 0.018 * float(nzn[j, i]) + 0.012 * math.sin(x * 14) * math.sin(z * 11)

    b.grid((0, 0, 0), (iw + 0.02, idp + 0.02), 56, 54, hf, MS, tile=0.8)
    # tachuelas (cabezas redondas) en la base de las dos caras visibles (+z y -x)
    for k in range(-4, 5):
        x = k * (W - 0.16) / 8
        b.cyl((x, 0.05, D / 2 - 0.03), 0.034, 0.07, MT, seg=10, axes=np.array([[1, 0, 0], [0, 0, -1], [0, 1, 0]], float))
    for k in range(-4, 5):
        z = k * (D - 0.16) / 8
        b.cyl((-W / 2 + 0.03, 0.05, z), 0.034, 0.07, MT, seg=10, axes=np.array([[0, -1, 0], [1, 0, 0], [0, 0, 1]], float))
    o = b.to_object("jardinera")
    col = col_obj("COL_jardinera", (0, 0, 0), (W, H, D))
    export_glb("jardinera", [o, col])
    txt = ""
    for i, (u, v, yaw) in enumerate(((440, 170, 30.0), (479, 190, -26.0), (527, 207, -38.0)), 1):
        q = gnd(u, v, plane=H)
        txt += place_block(f"jardinera_{i}", "jardinera", (float(q[0]), 0.0, float(q[2])), yaw, "  prop collide col\n") + "\n"
    write_place("jardineras", txt)


build()
