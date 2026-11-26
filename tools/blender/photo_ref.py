"""Utilidades para replicar la foto de referencia (dos capturas apiladas N/S, 751x1252) en espacio de imagen.
Modelo de camara = el de `render_map` (eye = target + dir*dist, fov vertical). Todo numpy; se usa dentro de Blender."""
import math
import numpy as np

W, HN = 751, 625          # cada captura: 751 x 625 (la foto mide 751x1252: N filas 0..624, S filas 627..1251)
S_ROW0 = 627
CAM = dict(pitch=35.0, fov=35.0, dist=18.0)   # calibracion (ver docs/BLENDER.md): pitch por la elipse de los discos, dist = escala supuesta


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
    dirt = ((r > g + 6) & (g > b - 4) & (r - b > 38) & (lum > 110)).astype(np.float32)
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
