"""Extraccion y re-vectorizacion de los circuitos de la plaza a partir de la foto rectificada (solo numpy).

Pasos: mascara de lineas beige por umbral -> limpieza -> esqueleto (Zhang-Suen) -> grafo de cadenas -> suavizado + simplificacion
(Douglas-Peucker) -> lista de polilineas en metros. El resultado se redibuja luego con ancho constante (obj_plaza.py)."""
import numpy as np


def box(a, rad):
    k = 2 * rad + 1
    pad = np.pad(a.astype(np.float32), rad, mode="edge")
    c = np.cumsum(np.cumsum(pad, 0), 1)
    c = np.pad(c, ((1, 0), (1, 0)))
    return (c[k:, k:] - c[:-k, k:] - c[k:, :-k] + c[:-k, :-k]) / (k * k)


def components(mask, min_px):
    """Quita componentes conexas (8-vecinos) de menos de min_px pixeles. Devuelve (mask limpia, lista de componentes)."""
    h, w = mask.shape
    lab = np.zeros(mask.shape, np.int32)
    out = np.zeros(mask.shape, bool)
    ys, xs = np.nonzero(mask)
    comps = []
    n = 0
    for y0, x0 in zip(ys, xs):
        if lab[y0, x0]:
            continue
        n += 1
        st = [(y0, x0)]
        lab[y0, x0] = n
        pts = []
        while st:
            y, x = st.pop()
            pts.append((y, x))
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    yy, xx = y + dy, x + dx
                    if 0 <= yy < h and 0 <= xx < w and mask[yy, xx] and not lab[yy, xx]:
                        lab[yy, xx] = n
                        st.append((yy, xx))
        if len(pts) >= min_px:
            p = np.array(pts)
            out[p[:, 0], p[:, 1]] = True
            comps.append(p)
    return out, comps


def thin(img):
    """Zhang-Suen vectorizado."""
    im = img.astype(np.uint8).copy()
    while True:
        changed = False
        for step in (0, 1):
            p = np.pad(im, 1)
            P2, P3, P4, P5, P6, P7, P8, P9 = (p[:-2, 1:-1], p[:-2, 2:], p[1:-1, 2:], p[2:, 2:], p[2:, 1:-1], p[2:, :-2], p[1:-1, :-2], p[:-2, :-2])
            nb = [P2, P3, P4, P5, P6, P7, P8, P9]
            B = sum(x.astype(np.int16) for x in nb)
            seq = nb + [P2]
            A = sum(((seq[i] == 0) & (seq[i + 1] == 1)).astype(np.int16) for i in range(8))
            if step == 0:
                c = (P2 * P4 * P6 == 0) & (P4 * P6 * P8 == 0)
            else:
                c = (P2 * P4 * P8 == 0) & (P2 * P6 * P8 == 0)
            rm = (im == 1) & (B >= 2) & (B <= 6) & (A == 1) & c
            if rm.any():
                im[rm] = 0
                changed = True
        if not changed:
            return im.astype(bool)


NB = [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)]


def chains(sk):
    """Esqueleto -> caminos de pixeles. Camina desde los extremos y, despues, desde pixeles sin visitar pegados a uno ya
    visitado (se antepone ese pixel para que el camino quede conectado). No hace falta detectar cruces."""
    h, w = sk.shape
    S = np.pad(sk, 1)
    deg = sum(np.roll(np.roll(S, dy, 0), dx, 1) for dy, dx in NB)[1:-1, 1:-1] * sk
    vis = np.zeros(sk.shape, bool)

    def nb(y, x):
        return [(y + dy, x + dx) for dy, dx in NB if 0 <= y + dy < h and 0 <= x + dx < w and sk[y + dy, x + dx]]

    def walk(start, prev=None):
        chain = [prev, start] if prev is not None else [start]
        vis[start] = True
        cur = start
        d = None
        while True:
            c = [q for q in nb(*cur) if not vis[q]]
            if not c:
                break
            if len(chain) >= 2:
                d = (cur[0] - chain[-2][0], cur[1] - chain[-2][1])

            def cost(q):
                m = abs(q[0] - cur[0]) + abs(q[1] - cur[1])        # 1 = 4-vecino, 2 = diagonal
                turn = 0 if d is None else (abs(q[0] - cur[0] - d[0]) + abs(q[1] - cur[1] - d[1]))
                return (turn, m)
            q = min(c, key=cost)
            vis[q] = True
            chain.append(q)
            cur = q
        return chain

    out = []
    for y, x in zip(*np.nonzero(sk & (deg == 1))):
        if not vis[y, x]:
            out.append(walk((y, x)))
    pend = True
    while pend:
        pend = False
        for y, x in zip(*np.nonzero(sk & ~vis)):
            if vis[y, x]:
                continue
            vn = [q for q in nb(y, x) if vis[q]]
            if vn:
                out.append(walk((y, x), vn[0]))
                pend = True
        if not pend:
            rest = np.argwhere(sk & ~vis)
            if len(rest):
                y, x = rest[0]
                out.append(walk((y, x)))
                pend = True
    return out, deg


def smooth(pts, k=2):
    """Media movil de los puntos interiores (extremos fijos)."""
    p = np.asarray(pts, np.float64)
    if len(p) < 2 * k + 2:
        return p
    q = p.copy()
    for i in range(1, len(p) - 1):
        a, b = max(0, i - k), min(len(p), i + k + 1)
        q[i] = p[a:b].mean(0)
    return q


def rdp(p, eps):
    if len(p) < 3:
        return p
    a, b = p[0], p[-1]
    ab = b - a
    L = np.hypot(*ab)
    if L < 1e-9:
        d = np.hypot(*(p - a).T)
    else:
        d = np.abs(ab[0] * (p[:, 1] - a[1]) - ab[1] * (p[:, 0] - a[0])) / L
    i = int(np.argmax(d))
    if d[i] > eps:
        l = rdp(p[: i + 1], eps)
        r = rdp(p[i:], eps)
        return np.vstack([l[:-1], r])
    return np.vstack([a, b])


def vectorize(mask, min_comp=25, spur=5, smooth_k=2, eps=0.6):
    """mask (bool) -> (polilineas [(N,2) en pixeles (x,y)], esqueleto, mapa de distancia chessboard aprox)."""
    m = box(mask, 1) > 0.5
    m, _ = components(m, min_comp)
    sk = thin(m)
    ch, deg = chains(sk)
    # distancia al borde (chessboard) por erosion iterada
    dt = np.zeros(m.shape, np.float32)
    cur = m.copy()
    for i in range(1, 12):
        dt[cur] = i
        pad = np.pad(cur, 1)
        cur = cur & pad[:-2, 1:-1] & pad[2:, 1:-1] & pad[1:-1, :-2] & pad[1:-1, 2:] & pad[:-2, :-2] & pad[:-2, 2:] & pad[2:, :-2] & pad[2:, 2:]
        if not cur.any():
            break
    S = np.pad(sk, 1)
    deg_all = sum(np.roll(np.roll(S, dy, 0), dx, 1) for dy, dx in NB)[1:-1, 1:-1] * sk
    res = []
    for c in ch:
        a = np.array(c)
        ends = [deg_all[tuple(a[0])] == 1, deg_all[tuple(a[-1])] == 1]
        if len(a) < spur and (ends[0] or ends[1]):
            continue     # espuela corta
        p = a[:, ::-1].astype(np.float64)       # (x,y)
        p = smooth(p, smooth_k)
        p = rdp(p, eps)
        res.append(p)
    return res, sk, dt, m
