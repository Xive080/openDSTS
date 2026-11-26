"""Utilidades para replicar la foto de referencia (dos capturas apiladas N/S, 751x1252) en espacio de imagen.
Modelo de camara = el de `render_map` (eye = target + dir*dist, fov vertical). Todo numpy; se usa dentro de Blender."""
import math
import numpy as np

W, HN = 751, 625          # cada captura: 751 x 625 (la foto mide 751x1252: N filas 0..624, S filas 627..1251)
S_ROW0 = 627
# Calibracion v2 (ver docs/BLENDER.md "Calibracion de camara"): pitch 37 (elipse de la tapa 0,60 y de los discos), fov 19,5 (aristas verticales:
# inclinacion ~0,12-0,14 a 250 px del centro; solape N/S), dist = f_px/55 (escala supuesta 55 px/m en el centro). ZN = objetivo z de la captura N.
CAM = dict(pitch=37.0, fov=19.5, dist=33.0)
ZN = -17.7
TARGET_N = (0.0, 0.0, ZN)
TARGET_S = (0.0, 0.0, 0.0)
CAM_N_ARG = "0,%g,%g,%g,0,0,%g" % (CAM["pitch"], CAM["dist"], CAM["fov"], ZN)       # render_map --cam (captura N)
CAM_S_ARG = "0,%g,%g,%g,0,0,0" % (CAM["pitch"], CAM["dist"], CAM["fov"])           # (captura S)


def cam_basis(pitch, dist, target):
    p = math.radians(pitch)
    d = np.array([0.0, math.sin(p), math.cos(p)])
    eye = np.asarray(target, float) + d * dist
    f = -d
    r = np.array([1.0, 0.0, 0.0])
    u = np.cross(r, f)
    return eye, f, r, u


def project(P, target, pitch=None, dist=None, fov=None, w=W, h=HN):
    """Puntos mundo (...,3) -> pixeles (x,y) con y hacia abajo; z de camara."""
    pitch = pitch or CAM["pitch"]; dist = dist or CAM["dist"]; fov = fov or CAM["fov"]
    eye, f, r, u = cam_basis(pitch, dist, target)
    d = np.asarray(P, float) - eye
    z = d @ f
    t = math.tan(math.radians(fov) / 2)
    x = (d @ r) / z / (t * w / h)
    y = (d @ u) / z / t
    return np.stack([(x + 1) * w / 2, (1 - y) * h / 2], -1), z


def unproject(px, py, target, plane_y=0.0, pitch=None, dist=None, fov=None, w=W, h=HN):
    """Pixeles -> punto (x, plane_y, z) del plano horizontal."""
    pitch = pitch or CAM["pitch"]; dist = dist or CAM["dist"]; fov = fov or CAM["fov"]
    eye, f, r, u = cam_basis(pitch, dist, target)
    t = math.tan(math.radians(fov) / 2)
    nx = (np.asarray(px, float) / w * 2 - 1) * t * w / h
    ny = (1 - np.asarray(py, float) / h * 2) * t
    d = f[None] if np.ndim(nx) == 0 else f
    dirv = f + nx[..., None] * r + ny[..., None] * u
    s = (plane_y - eye[1]) / dirv[..., 1]
    return eye + dirv * s[..., None]


def box_blur(a, rad):
    k = 2 * rad + 1
    pad = np.pad(a, rad, mode="edge")
    c = np.cumsum(np.cumsum(pad, 0), 1)
    c = np.pad(c, ((1, 0), (1, 0)))
    return (c[k:, k:] - c[:-k, k:] - c[k:, :-k] + c[:-k, :-k]) / (k * k)


def classes(img):
    """img (H,W,3) 0..1 en el espacio de la foto -> dict de mascaras float (agua, plaza, tierra, arbol)."""
    r, g, b = [img[..., i] * 255 for i in range(3)]
    lum = 0.3 * r + 0.59 * g + 0.11 * b
    water = ((b > r + 25) & (b > 60) & (g > r)).astype(np.float32)
    gray = ((np.abs(r - g) < 20) & (np.abs(g - b) < 32) & (lum > 80) & (lum < 200)).astype(np.float32)
    dirt = ((r > g + 6) & (g > b - 4) & (r - b > 36) & (lum > 92)).astype(np.float32)
    tree = ((g > r) & (lum < 105) & (g - b > 8)).astype(np.float32)
    return dict(water=water, gray=gray, dirt=dirt, tree=tree, lum=lum)


def load_ref(path):
    """Foto -> array (1252,751,3) float 0..1 con fila 0 arriba (usa bpy)."""
    import bpy
    im = bpy.data.images.load(path)
    w, h = im.size
    a = np.empty(w * h * 4, np.float32)
    im.pixels.foreach_get(a)
    bpy.data.images.remove(im)
    return a.reshape(h, w, 4)[::-1, :, :3].copy()


def halves(ref):
    return ref[:HN], ref[S_ROW0:S_ROW0 + HN]


def sample_half(arr, u, v):
    """Muestreo vecino mas cercano con validez; arr (HN,W[,C]); u,v pixeles."""
    ui = np.floor(u).astype(int)
    vi = np.floor(v).astype(int)
    ok = (ui >= 0) & (ui < W) & (vi >= 0) & (vi < HN)
    out = arr[np.clip(vi, 0, HN - 1), np.clip(ui, 0, W - 1)]
    return out, ok


def calibrate(cls_n, cls_s, pitches=(31, 33, 35, 37, 39, 42), zs=np.arange(-26.0, -12.0, 0.1), dist=None):
    """Busca (pitch, ZN) que hace coincidir la zona comun (borde de la plaza) entre las dos capturas.
    cls_*: mapa 'gris' suavizado (HN,W). Devuelve lista ordenada (error, pitch, ZN)."""
    xs = np.arange(-9, 9.01, 0.15)
    zq = np.arange(-13, 1.01, 0.15)
    X, Z = np.meshgrid(xs, zq)
    G = np.stack([X, np.zeros_like(X), Z], -1)
    res = []
    for p in pitches:
        us, zc = project(G, (0, 0, 0), pitch=p, dist=dist)
        gs, oks = sample_half(cls_s, us[..., 0], us[..., 1])
        for zn in zs:
            un, zc2 = project(G, (0, 0, zn), pitch=p, dist=dist)
            gn, okn = sample_half(cls_n, un[..., 0], un[..., 1])
            ok = oks & okn & (us[..., 1] > 8) & (un[..., 1] < HN - 8)
            if ok.sum() < 400:
                continue
            res.append((float(np.abs(gn - gs)[ok].mean()), p, float(zn), int(ok.sum())))
    res.sort()
    return res


def bilinear(arr, u, v):
    """Muestreo bilineal (centro de pixel en +0.5) de arr (H,W,C) en pixeles u,v; fuera -> borde."""
    h, w = arr.shape[:2]
    x = np.asarray(u, np.float32) - 0.5
    y = np.asarray(v, np.float32) - 0.5
    x0 = np.floor(x).astype(int)
    y0 = np.floor(y).astype(int)
    fx = (x - x0)[..., None]
    fy = (y - y0)[..., None]
    x0c, x1c = np.clip(x0, 0, w - 1), np.clip(x0 + 1, 0, w - 1)
    y0c, y1c = np.clip(y0, 0, h - 1), np.clip(y0 + 1, 0, h - 1)
    return (arr[y0c, x0c] * (1 - fx) + arr[y0c, x1c] * fx) * (1 - fy) + (arr[y1c, x0c] * (1 - fx) + arr[y1c, x1c] * fx) * fy


def inside(u, v, margin=0):
    return (u >= margin) & (u < W - margin) & (v >= margin) & (v < HN - margin)


# ---- camara antigua (v1) y migracion de coordenadas medidas con ella --------------------------------------------------
OLD_CAM = dict(pitch=35.0, fov=35.0, dist=18.0)
OLD_ZN = -18.8


def remap_old(x, z, half="N", plane_y=0.0):
    """Punto de mundo (x, z) medido con la camara v1 -> el punto que cae en el mismo pixel con la camara actual (mismo plano y)."""
    t_old = (0.0, 0.0, OLD_ZN) if half == "N" else (0.0, 0.0, 0.0)
    t_new = TARGET_N if half == "N" else TARGET_S
    px, _ = project(np.array([x, plane_y, z], float), t_old, pitch=OLD_CAM["pitch"], dist=OLD_CAM["dist"], fov=OLD_CAM["fov"])
    p = unproject(float(px[0]), float(px[1]), t_new, plane_y=plane_y)
    return float(p[0]), float(p[2])


# ---- entidades .dmap que emiten los scripts obj_*.py (build_map.py / dmap_merge.py las fusionan en el .dmap fuente) ----------
GLB_REL = "../../../../../DSTS-textures/maps"       # ruta de los GLB relativa al .dmap (crates/world/examples/maps)


def entity_block(name, glb, pos, yaw_deg=0.0, collide="none"):
    a = math.radians(yaw_deg) / 2
    s = f"entity {name} model {GLB_REL}/{glb}\n  pos {pos[0]:.3f} {pos[1]:.3f} {pos[2]:.3f}\n"
    if abs(yaw_deg) > 1e-6:
        s += f"  rot 0.00000 {math.sin(a):.5f} 0.00000 {math.cos(a):.5f}\n"
    return s + f"  prop collide {collide}\n"


def emit_entity(*a, **k):
    print(entity_block(*a, **k), flush=True)
