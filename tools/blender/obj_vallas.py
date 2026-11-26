"""Vallas/escaleras azules metalicas (5 piezas sueltas junto a la caseta negra y la casa beige) y saco marron.
Replica de la foto (captura N). Salidas: <out>/vallas.glb (grupo con origen en el suelo en el centroide) y <out>/saco.glb."""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_lib import *  # noqa

N = TEXN


def tex_steel(name):
    n = N
    g = fnoise(n, 0.3, 21)
    m = fnoise(n, 1.7, 22)
    col = np.broadcast_to(rgb(22, 92, 120), (n, n, 3)).copy() * (1 + 0.12 * g[..., None] + 0.2 * m[..., None])
    rust = np.maximum(0.9 * sstep(1.6, 2.3, fnoise(n, 1.25, 23) + 0.7 * fnoise(n, 0.7, 24)), 0.5 * sstep(1.2, 2.0, fnoise(n, 0.8, 25)))
    col = mix(col, rgb(150, 72, 30), rust * 0.9)
    wear = sstep(2.0, 2.8, fnoise(n, 0.6, 26))
    col = mix(col, rgb(78, 140, 150), wear * 0.5)
    return pbr(name, col, np.clip(0.45 + 0.35 * rust - 0.1 * wear, 0.2, 1), np.clip(0.6 - 0.5 * rust, 0, 1), 0.05 * g - 0.1 * rust, 1.5, alb_res=1024, nrm_res=512)


def tex_burlap(name):
    n = N
    yy, xx = np.meshgrid(np.arange(n), np.arange(n), indexing="ij")
    per = n / 24.0                                              # 24 hilos por tile
    weave = (np.sin(xx / per * 2 * np.pi) * 0.5 + 0.5) * (np.sin(yy / per * 2 * np.pi) * 0.5 + 0.5)
    weave = 0.5 * (weave + ((np.sin(xx / per * 2 * np.pi + np.pi) * 0.5 + 0.5) * (np.sin(yy / per * 2 * np.pi + np.pi) * 0.5 + 0.5)))
    g = fnoise(n, 0.35, 31)
    m = fnoise(n, 1.6, 32)
    col = np.broadcast_to(rgb(80, 58, 30), (n, n, 3)).copy() * (0.78 + 0.32 * weave[..., None]) * (1 + 0.1 * g[..., None] + 0.22 * m[..., None])
    st = sstep(1.0, 2.2, fnoise(n, 1.8, 33))
    col = mix(col, rgb(52, 40, 22), st * 0.55)
    return pbr(name, col, 0.95, 0.0, weave * 0.6 + 0.1 * g, 2.0, alb_res=1024, nrm_res=1024)


def fences(b, M, org):
    """Cada pieza: lista de (tipo, ...) con coordenadas en px de la foto; las alturas salen de solve_height / planos."""
    def P(px, py, h):
        q = gnd(px, py, plane=h) - org
        return np.array([q[0], h, q[2]])

    def post(bx, by, ty, t=0.075):
        base = gnd(bx, by)
        h = solve_height(base, ty)
        q = base - org
        b.box((q[0], 0.0, q[2]), (t, h, t), M, bevel=0.007, seg=1, tile=0.5)
        return h

    # vallas A (junto a la esquina izquierda de la caseta negra)
    hA1 = post(150.5, 404, 373)
    hA2 = post(157, 412, 390)
    b.beam(P(137.6, 421.6, 0.05), P(159.4, 393.6, hA2 * 0.92), 0.05, M, tile=0.5)
    b.beam(P(150.5, 373, hA1), P(169, 377, hA1 * 0.9), 0.05, M, tile=0.5)
    # vallas B (entre la caseta negra y la casa beige)
    hB1 = post(280, 372, 345)
    hB2 = post(298.5, 372, 351)
    hB3 = post(306, 383, 362)
    hB4 = post(294, 400, 387)
    b.beam(P(272, 342, hB1 * 0.98), P(298, 358, hB2 * 0.95), 0.05, M, tile=0.5)
    b.beam(P(302, 340, hB3 * 1.2), P(310, 360, hB3 * 0.8), 0.05, M, tile=0.5)
    b.beam(P(310, 360, hB3 * 0.8), P(294, 388, 0.05), 0.05, M, tile=0.5)


def build():
    reset()
    M = tex_steel("valla_azul")
    org = (gnd(150, 412) + gnd(306, 383)) / 2
    org = np.array([float(org[0]), 0.0, float(org[2])])
    b = Bld("vallas", seed=3)
    fences(b, M, org)
    o = b.to_object("vallas")
    export_glb("vallas", [o])
    write_place("vallas", place_block("vallas", "vallas", org, 0.0, "  prop collide none\n"))
    # saco: elipsoide aplastado con ruido, tejido de arpillera
    reset()
    MB = tex_burlap("saco_arpillera")
    nz = fnoise(256, 1.5, 7)

    def noise(p):
        i = int((p[0] * 0.5 + 0.5) * 255) % 256
        j = int((p[2] * 0.5 + 0.5) * 255) % 256
        return 1.0 + 0.07 * float(nz[j, i]) + 0.05 * math.sin(p[0] * 5 + p[2] * 3)

    b = Bld("saco", seed=4)
    b.ellipsoid((0, 0.1, 0), (0.24, 0.11, 0.19), MB, noise=noise, sub=4, yaw=20, tile=0.25, flat_base=0.7)
    # costura/boca anudada (bultito superior)
    b.ellipsoid((0.02, 0.19, -0.02), (0.07, 0.04, 0.06), MB, noise=None, sub=2, yaw=0, tile=0.25)
    o = b.to_object("saco")
    export_glb("saco", [o])
    q = gnd(258.5, 375, plane=0.08)
    write_place("saco", place_block("saco", "saco", (float(q[0]), 0.0, float(q[2])), 0.0, "  prop collide none\n"))


build()
