"""Losa negra delante de la caseta negra (placa baja con placa gris clara en la esquina). Replica de la foto (captura N, px 185..250 x 370..420).
Salida: <out>/losa.glb (origen: centro de la base, +Y arriba)."""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_lib import *  # noqa

N = TEXN


def tex_slab(name):
    n = N
    g = fnoise(n, 0.3, 3)
    m = fnoise(n, 1.7, 4)
    col = np.broadcast_to(rgb(30, 29, 28), (n, n, 3)).copy() * (1 + 0.10 * g[..., None] + 0.12 * m[..., None])
    sc = sstep(2.2, 3.0, fnoise(n, 0.45, 5))                   # arañazos/desgaste claros
    col = mix(col, rgb(66, 66, 64), sc * 0.55)
    st = sstep(0.8, 2.2, fnoise(n, 1.9, 6))
    col = mix(col, rgb(40, 38, 33), st * 0.5)                  # polvo
    h = 0.08 * g - 0.2 * sc
    return pbr(name, col, np.clip(0.55 + 0.3 * sc - 0.1 * m, 0.25, 1), 0.1, h, 1.5, alb_res=1024, nrm_res=1024)


def tex_plate(name):
    n = N // 2
    g = fnoise(n, 0.3, 8)
    m = fnoise(n, 1.7, 9)
    col = np.broadcast_to(rgb(70, 72, 72), (n, n, 3)).copy() * (1 + 0.08 * g[..., None] + 0.10 * m[..., None])
    sc = sstep(2.2, 3.0, fnoise(n, 0.45, 10))
    col = mix(col, rgb(100, 100, 98), sc * 0.5)
    return pbr(name, col, np.clip(0.42 + 0.2 * m * 0.3, 0.2, 1), 0.5, 0.05 * g, 1.2, alb_res=512, nrm_res=512)


def build():
    reset()
    M = tex_slab("losa_negro")
    MP = tex_plate("losa_placa")
    # medidas de la foto: esquinas del plano superior (px de la captura N) -> metros
    pts = [gnd(*p) for p in ((193, 373), (247, 373), (247, 417), (188, 417))]
    ctr = sum(pts) / 4
    w = float(np.hypot(*(pts[1] - pts[0])[[0, 2]]))
    d = float(np.hypot(*(pts[3] - pts[0])[[0, 2]]))
    ex = (pts[1] - pts[0] + pts[2] - pts[3]) / 2
    yaw = math.degrees(math.atan2(-ex[2], ex[0]))
    T = 0.075
    print(f"[losa] c={ctr} w={w:.3f} d={d:.3f} yaw={yaw:.1f}")
    b = Bld("losa", seed=2)
    b.box((0, 0, 0), (w, T, d), M, bevel=0.012, seg=2, tile=1.0)
    # placa gris clara pegada a la esquina trasera derecha (en la foto: 229..247 x 380..384)
    b.box((w / 2 - 0.20, T - 0.002, -d / 2 + 0.17), (0.34, 0.016, 0.10), MP, bevel=0.004, seg=1, tile=0.4)
    o = b.to_object("losa")
    col = col_obj("COL_losa", (0, 0, 0), (w, T, d))
    export_glb("losa", [o, col])
    write_place("losa", place_block("losa", "losa", (float(ctr[0]), 0.0, float(ctr[2])), yaw, "  prop collide none\n"))


build()
