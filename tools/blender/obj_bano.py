"""Bano de la izquierda (techo solar con borde rojo, 4 postes de hormigon con capuchones rojos, suelo de hormigon, inodoro turco).
Replica de la foto de referencia (captura N, px 0..145 x 225..425). Salida: <out>/bano.glb (origen: centro de la base, +Y arriba).
Uso: flatpak run ... Blender -b -P obj_bano.py -- [out=carpeta] [texn=2048]"""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_lib import *  # noqa

N = TEXN
W_POST_C = 1.754          # distancia entre ejes de los postes (medida en la foto)
D_POST_C = 1.72           # entre ejes de los postes delanteros y traseros
POST = 0.26
H_POST = 1.69             # suelo -> cara inferior del techo
ROOF_T = 0.27
ROOF_W, ROOF_D = W_POST_C + POST + 0.10, D_POST_C + POST + 0.10
YAW = 10.0


def tex_concrete(seed, base, rust_amt, name, dark=1.0, rough=0.88, res=1024):
    n = N
    g = fnoise(n, 0.35, seed)                  # grano fino
    m = fnoise(n, 1.6, seed + 1)               # manchas grandes
    pit = fnoise(n, 0.9, seed + 2)
    col = np.broadcast_to(base * dark, (n, n, 3)).copy()
    col *= (1 + 0.05 * g[..., None] + 0.07 * m[..., None])
    # puntitos oscuros (poros) y claros
    col *= (1 - 0.28 * sstep(1.9, 2.6, pit)[..., None])
    # oxido: motas pequenas naranja-marron
    rs = fnoise(n, 1.1, seed + 3)
    spots = fnoise(n, 1.25, seed + 7) + 0.7 * fnoise(n, 0.7, seed + 8)
    rust = np.maximum(0.85 * sstep(1.55, 2.25, spots), 0.6 * sstep(0.8, 2.2, rs) * sstep(1.0, 1.8, spots)) * rust_amt
    col = mix(col, rgb(122, 74, 44) * dark ** 0.5, rust)
    col = mix(col, rgb(88, 64, 40) * dark ** 0.5, rust * sstep(0.2, 1.0, fnoise(n, 0.4, seed + 5)) * 0.8)
    # vetas de suciedad vertical
    streak = sstep(0.0, 1.8, fnoise(n, 1.9, seed + 6))
    col *= (1 - 0.18 * streak[..., None])
    h = 0.10 * g + 0.05 * pit - 0.25 * rust
    rg = np.clip(rough + 0.05 * g - 0.2 * rust, 0.4, 1)
    return pbr(name, col, rg, 0.0, h, 2.5, alb_res=res, nrm_res=1024 if res >= 2048 else 512)


def tex_redpaint(seed, name):
    n = N
    g = fnoise(n, 0.4, seed)
    m = fnoise(n, 1.5, seed + 1)
    base = rgb(104, 44, 38)
    col = np.broadcast_to(base, (n, n, 3)).copy() * (1 + 0.05 * g[..., None] + 0.10 * m[..., None])
    chip = sstep(1.2, 2.0, fnoise(n, 1.0, seed + 2) + 0.5 * fnoise(n, 0.4, seed + 3))
    col = mix(col, rgb(150, 100, 84), chip * 0.55)           # pintura levantada (mas clara)
    rust = sstep(1.5, 2.3, fnoise(n, 1.1, seed + 4))
    col = mix(col, rgb(104, 62, 34), rust * 0.8)
    dirt = sstep(0.0, 2.0, fnoise(n, 1.8, seed + 5))
    col *= (1 - 0.22 * dirt[..., None])
    h = 0.12 * g + 0.2 * chip
    return pbr(name, col, np.clip(0.62 + 0.15 * chip - 0.05 * g, 0.3, 1), 0.0, h, 2.0, alb_res=2048, nrm_res=1024)


def tex_solar(name):
    n = N
    yy, xx = np.meshgrid((np.arange(n) + .5) / n, (np.arange(n) + .5) / n, indexing="ij")   # u=xx (ancho), v=yy (profundo)
    g = fnoise(n, 0.5, 11)
    m = fnoise(n, 1.8, 12)
    m2 = fnoise(n, 1.3, 15)
    col = np.broadcast_to(rgb(54, 52, 45), (n, n, 3)).copy() * (1 + 0.12 * m[..., None] + 0.04 * g[..., None])
    col = mix(col, rgb(52, 66, 62), sstep(0.2, 1.2, m2) * 0.55)          # zonas verdosas
    col = mix(col, rgb(76, 58, 46), sstep(0.6, 1.8, fnoise(n, 1.6, 16)) * 0.5)   # zonas pardas
    stripes = np.zeros((n, n), np.float32)
    for k in range(1, 5):
        u0 = k / 5.0
        stripes = np.maximum(stripes, np.exp(-(((xx - u0) / 0.011) ** 2)))
    stripes *= (0.75 + 0.25 * sstep(-1, 1, fnoise(n, 1.2, 17)))
    col = mix(col, rgb(100, 102, 88), stripes * 0.5)
    dirt = sstep(0.5, 2.2, fnoise(n, 1.7, 13))
    col = mix(col, rgb(84, 74, 58), dirt * 0.3)
    return pbr(name, col, np.clip(0.34 + 0.4 * dirt + 0.1 * g, 0.15, 1), 0.2, 0.04 * g, 1.0, alb_res=2048, nrm_res=512)


def tex_porcelain(name):
    n = N
    g = fnoise(n, 0.4, 31)
    col = np.broadcast_to(rgb(146, 144, 130), (n, n, 3)).copy() * (1 + 0.03 * g[..., None])
    st = sstep(0.8, 2.2, fnoise(n, 1.7, 32))
    col = mix(col, rgb(120, 112, 90), st * 0.45)
    cr = sstep(2.6, 3.4, fnoise(n, 0.7, 33))
    col = mix(col, rgb(90, 84, 70), cr * 0.5)
    return pbr(name, col, np.clip(0.55 + 0.3 * st, 0.4, 1), 0.0, 0.05 * g, 1.0, alb_res=1024, nrm_res=256)


def build():
    reset()
    M_post = tex_concrete(1, rgb(150, 148, 128), 0.8, "bano_poste", 0.86, 0.88, 2048)
    M_floor = tex_concrete(21, rgb(104, 106, 98), 0.6, "bano_suelo", 0.78, 0.85)
    M_red = tex_redpaint(41, "bano_rojo")
    M_solar = tex_solar("bano_panel")
    M_por = tex_porcelain("bano_porcelana")
    M_wall = tex_concrete(61, rgb(86, 78, 64), 0.5, "bano_pared", 0.7, 0.92)
    M_cist = flat_mat("bano_cisterna", (0.30, 0.30, 0.28), 0.4)
    M_bowl = flat_mat("bano_cuenco", (0.34, 0.34, 0.31), 0.6)
    M_dark = flat_mat("bano_tuberia", (0.012, 0.012, 0.012), 0.45, 0.7)
    M_brown = tex_concrete(81, rgb(150, 100, 58), 0.4, "bano_viga", 0.9, 0.9)
    b = Bld("bano", seed=5)
    TILE = 0.5
    # suelo de hormigon (placa baja, algo mas ancha que los postes)
    FW, FD = W_POST_C + POST + 0.04, D_POST_C + POST + 0.04
    b.box((0, 0, 0), (FW, 0.07, FD), M_floor, bevel=0.012, tile=1.2)
    # postes (4), con capuchon rojo en la base
    px, pz = W_POST_C / 2, D_POST_C / 2
    for sx in (-1, 1):
        for sz in (-1, 1):
            c = (sx * px, 0, sz * pz)
            b.box((c[0], 0.0, c[2]), (POST + 0.04, 0.15, POST + 0.04), M_red, bevel=0.012, tile=0.6)
            b.box((c[0], 0.14, c[2]), (POST, H_POST - 0.14, POST), M_post, bevel=0.012, tile=TILE)
    # pared de fondo (oscura) y viga marron que se ve bajo el techo
    b.box((0, 0.07, -pz + 0.02), (W_POST_C - 0.02, H_POST - 0.1, 0.06), M_wall, bevel=0.004, tile=0.9)
    b.box((0, H_POST - 0.46, -pz + 0.065), (W_POST_C - 0.02, 0.32, 0.04), M_brown, bevel=0.004, tile=0.9)
    # deposito/cisterna a la derecha-fondo y tuberia negra que baja hacia el inodoro
    b.box((px - 0.42, 0.07, -pz + 0.32), (0.42, 0.62, 0.34), M_cist, bevel=0.02, seg=3, tile=0.8)
    b.beam((px - 0.42, 0.55, -pz + 0.32), (0.12, 0.40, -pz + 0.28), 0.07, M_dark, bevel=0.015, seg=2)
    b.beam((0.12, 0.40, -pz + 0.28), (0.12, 0.30, -pz + 0.46), 0.07, M_dark, bevel=0.015, seg=2)
    # inodoro turco: cuerpo con cuenco hundido en pendiente (paredes + fondo inclinado), labio delantero redondeado
    tx, tz = -0.24, -0.04
    TW, TD, TH = 0.80, 0.90, 0.20
    b.box((tx, 0.07, tz), (TW, 0.05, TD), M_por, bevel=0.02, seg=2, tile=0.9)                      # base
    b.box((tx, 0.07, tz - TD / 2 + 0.08), (TW, TH, 0.16), M_por, bevel=0.045, seg=3, tile=0.9)     # pared trasera
    for sx in (-1, 1):
        b.box((tx + sx * (TW / 2 - 0.08), 0.07, tz), (0.16, TH * 0.92, TD), M_por, bevel=0.05, seg=3, tile=0.9)
    b.box((tx, 0.07, tz + TD / 2 - 0.07), (TW, TH * 0.5, 0.14), M_por, bevel=0.05, seg=3, tile=0.9)   # labio delantero bajo
    b.box((tx, 0.115, tz + 0.04), (TW - 0.26, 0.02, TD - 0.34), M_bowl, bevel=0.01, tile=0.9, tilt=-6)   # fondo del cuenco (pendiente)
    b.box((tx, 0.095, tz - 0.27), (0.34, 0.012, 0.16), M_dark, bevel=0.004, tile=0.9)              # sumidero oscuro
    # techo: losa roja + panel solar hundido 1 cm
    yr = H_POST
    b.box((0, yr, 0), (ROOF_W, ROOF_T, ROOF_D), M_red, bevel=0.014, seg=2, tile=0.6)
    PW, PD = ROOF_W - 0.20, ROOF_D - 0.20
    b.box((0, yr + ROOF_T - 0.012, 0), (PW, 0.03, PD), M_solar, bevel=0.004, seg=1, tile=1.0,
          uvmode=lambda p, nrm: (p[0] / PW + 0.5, -p[2] / PD + 0.5) if abs(nrm[1]) > 0.5 else (p[0] + p[2], p[1]))
    o = b.to_object("bano")
    cols = [col_obj("COL_bano_poste_%d%d" % (i, j), (sx * px, 0, sz * pz), (POST + 0.04, H_POST, POST + 0.04))
            for i, sx in enumerate((-1, 1)) for j, sz in enumerate((-1, 1))]
    cols.append(col_obj("COL_bano_techo", (0, H_POST, 0), (ROOF_W, ROOF_T, ROOF_D)))
    export_glb("bano", [o] + cols)
    # colocacion: centro de la base a partir de las bases de los postes delanteros medidos en la foto
    Lp, Rp = gnd(20.5, 415), gnd(133.5, 402.5)
    F = (Lp + Rp) / 2
    yw = math.degrees(math.atan2(-(Rp - Lp)[2], (Rp - Lp)[0]))
    front = np.array([math.sin(math.radians(yw)), 0, math.cos(math.radians(yw))])
    c = F - front * (pz + POST / 2 - 0.0)
    c[1] = 0.0
    write_place("bano", place_block("bano", "bano", c, yw, "  prop collide col\n"))


build()
