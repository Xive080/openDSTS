"""Huerto de arriba a la izquierda: bancal de tierra con 3 hileras (surcos) y 9 plantas (bulbos pardo-rojizos con brote claro).
Replica de la foto (captura N, px 175..315 x 140..200). Salida: <out>/huerto.glb (origen: centro de la base del bancal)."""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_lib import *  # noqa

N = TEXN
BW, BD = 2.85, 2.2            # extension del bancal (x a lo largo de las hileras, z)
ROWS_Z = (-0.52, 0.04, 0.58)


def tex_soil(name):
    n = N
    yy, xx = np.meshgrid((np.arange(n) + .5) / n, (np.arange(n) + .5) / n, indexing="ij")   # u = x/BW+.5, v = z/BD+.5
    g = fnoise(n, 0.3, 61)
    m = fnoise(n, 1.4, 62)
    col = np.broadcast_to(rgb(152, 120, 90), (n, n, 3)).copy() * (1 + 0.10 * g[..., None] + 0.22 * m[..., None])
    clod = sstep(1.0, 2.0, fnoise(n, 1.1, 63))
    col = mix(col, rgb(96, 70, 48), clod * 0.5)
    dust = sstep(1.4, 2.5, fnoise(n, 1.3, 64))
    col = mix(col, rgb(160, 130, 100), dust * 0.35)
    peb = speckle(n, 65, 0.0008, 2)
    col = mix(col, rgb(140, 128, 110), peb * 0.6)
    # surcos oscuros entre hileras (ondulados) y borde
    w = fnoise(n, 1.8, 66)
    fur = np.zeros((n, n), np.float32)
    for zc in ((ROWS_Z[0] + ROWS_Z[1]) / 2 + 0.02, (ROWS_Z[1] + ROWS_Z[2]) / 2):
        vc = zc / BD + 0.5 + 0.012 * w
        fur = np.maximum(fur, np.exp(-(((yy - vc) / 0.012) ** 2)))
    col = mix(col, rgb(70, 48, 32), fur * 0.7)
    return pbr(name, col, 0.97, 0.0, 0.3 * g + 0.55 * clod + 0.2 * m - 0.4 * fur, 3.0, alb_res=2048, nrm_res=1024)


def tex_bulb(name):
    n = N // 2
    g = fnoise(n, 0.4, 71)
    m = fnoise(n, 1.5, 72)
    col = np.broadcast_to(rgb(150, 76, 52), (n, n, 3)).copy() * (1 + 0.10 * g[..., None] + 0.25 * m[..., None])
    st = sstep(1.0, 2.2, fnoise(n, 1.4, 73))
    col = mix(col, rgb(94, 52, 36), st * 0.5)
    hl = sstep(1.6, 2.6, fnoise(n, 0.9, 74))
    col = mix(col, rgb(172, 104, 78), hl * 0.35)
    return pbr(name, col, 0.65, 0.0, 0.1 * g, 1.5, alb_res=1024, nrm_res=512, orm_res=128)


def tex_sprout(name):
    n = 512
    g = fnoise(n, 0.4, 81)
    col = np.broadcast_to(rgb(206, 210, 176), (n, n, 3)).copy() * (1 + 0.1 * g[..., None])
    return pbr(name, col, 0.7, 0.0, None, 1.0, alb_res=256, orm_res=64)


def build():
    reset()
    MS = tex_soil("huerto_tierra")
    MB = tex_bulb("huerto_bulbo")
    MG = tex_sprout("huerto_brote")
    nzn = fnoise(256, 1.2, 12)

    def mask(x, z):
        # contorno organico: superelipse con ruido de borde
        r = (abs(x) / (BW / 2)) ** 3.2 + (abs(z) / (BD / 2)) ** 2.6
        j = 0.08 * float(nzn[int((z / BD + 0.5) * 255) % 256, int((x / BW + 0.5) * 255) % 256])
        return 1.0 - r + j

    def hf(x, z):
        mk = mask(x, z)
        t = float(sstep(0.0, 0.25, np.asarray(mk)))
        ridge = sum(math.exp(-((z - rz) / 0.17) ** 2) for rz in ROWS_Z)                 # lomos de las hileras
        lump = 0.014 * float(nzn[int((z / BD + 0.5) * 255) % 256, int((x / BW + 0.5) * 255) % 256]) + 0.008 * math.sin(x * 9 + z * 5)
        return 0.006 + t * (0.03 + 0.07 * ridge + lump)

    b = Bld("huerto", seed=8)
    b.grid((0, 0, 0), (BW, BD), 150, 100, hf, MS, uvmode=lambda p, nr: (p[0] / BW + 0.5, p[2] / BD + 0.5), keep=lambda x, z: mask(x, z) > 0.0)
    # plantas: 3 hileras x 3 (posiciones medidas en la foto: px captura N)
    org_px = (245.0, 172.0)
    o = gnd(245.0, 176.0, plane=0.0)
    yaw = 8.0
    cy, sy = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    plants = [(210, 158), (241.7, 156.7), (272.5, 152.5), (214, 176.7), (248, 173), (278, 170), (217.5, 190.5), (252.5, 191), (283, 188.7)]
    nzb = fnoise(64, 1.0, 5)
    for (px, py) in plants:
        q = gnd(px, py, plane=0.12) - o
        x = q[0] * cy - q[2] * sy       # a ejes locales del bancal (x a lo largo de las hileras)
        z = q[0] * sy + q[2] * cy
        top = float(hf(x, z))
        rr = 0.105
        b.ellipsoid((x, top + 0.045, z), (rr, rr * 0.95, rr), MB, noise=lambda p: 1 + 0.06 * math.sin(p[0] * 7 + p[2] * 5), sub=3, yaw=px * 3, tile=0.2)
        b.cyl((x, top + 0.045 + rr * 0.8, z), 0.03, 0.075, MG, seg=8, tile=0.1, r2=0.014)
        b.ellipsoid((x - 0.02, top + 0.045 + rr * 0.8 + 0.075, z + 0.01), (0.035, 0.024, 0.024), MG, noise=None, sub=2, yaw=0, tile=0.1)
        b.ellipsoid((x + 0.028, top + 0.045 + rr * 0.8 + 0.06, z - 0.01), (0.03, 0.022, 0.022), MG, noise=None, sub=2, yaw=0, tile=0.1)
    ob = b.to_object("huerto")
    export_glb("huerto", [ob])
    write_place("huerto", place_block("huerto", "huerto", (float(o[0]), 0.0, float(o[2])), yaw, "  prop collide none\n"))


build()
