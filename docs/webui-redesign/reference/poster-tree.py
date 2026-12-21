"""Procedural spruce with rainbow-spiral lights, rendered to the base layer of the poster.

Usage: python3 tree.py SCALE OUT.png   (SCALE 1.0 = A3 at 300 dpi, 3508 x 4961)
"""
import sys, zlib, struct, math, time
import numpy as np

T0 = time.time()
SCALE = float(sys.argv[1]) if len(sys.argv) > 1 else 0.25
OUT = sys.argv[2] if len(sys.argv) > 2 else "base.png"
TWIST = float(sys.argv[3]) if len(sys.argv) > 3 else 1.0
ANIM_TIME = float(sys.argv[4]) if len(sys.argv) > 4 else 0.0
W, H = int(round(3508 * SCALE)), int(round(4961 * SCALE))
rng = np.random.default_rng(20261222)


def log(*a):
    print(f"[{time.time() - T0:6.1f}s]", *a, flush=True)


# ---------------------------------------------------------------- helpers
def save_png(path, img):
    a = (np.clip(img, 0, 1) * 255 + 0.5).astype(np.uint8)
    h, w, _ = a.shape
    raw = np.concatenate([np.zeros((h, 1), np.uint8), a.reshape(h, w * 3)], 1).tobytes()

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)))
        f.write(chunk(b"IDAT", zlib.compress(raw, 6)))
        f.write(chunk(b"IEND", b""))


def box1(a, r, axis):
    if r < 1:
        return a
    n = a.shape[axis]
    pad = [(0, 0)] * a.ndim
    pad[axis] = (r + 1, r)
    c = np.cumsum(np.pad(a, pad, mode="edge"), axis=axis, dtype=np.float64)
    hi = np.take(c, np.arange(2 * r + 1, 2 * r + 1 + n), axis=axis)
    lo = np.take(c, np.arange(0, n), axis=axis)
    return ((hi - lo) / (2 * r + 1)).astype(np.float32)


def gblur(a, sigma):
    if sigma < 0.5:
        return a
    if sigma > 6:
        f = int(sigma // 3)
        h, w = a.shape[:2]
        hh, ww = (h + f - 1) // f, (w + f - 1) // f
        p = np.pad(a, [(0, hh * f - h), (0, ww * f - w)] + [(0, 0)] * (a.ndim - 2), mode="edge")
        s = p.reshape(hh, f, ww, f, *a.shape[2:]).mean(axis=(1, 3))
        s = gblur(s, sigma / f)
        u = np.repeat(np.repeat(s, f, 0), f, 1)[:h, :w]
        return gblur(u, f * 0.6)
    r = max(1, int(round(math.sqrt(12 * sigma * sigma / 3 + 1) / 2)))
    for _ in range(3):
        a = box1(box1(a, r, 0), r, 1)
    return a


def hsv(h, s=1.0, v=1.0):
    """Same as lightfx::Color::hsv."""
    h = np.where(h < 0, 1 + np.modf(h)[0], np.modf(h)[0])
    c = v * s
    x = c * (1 - np.abs((h * 6) % 2 - 1))
    z = np.zeros_like(h)
    i = np.floor(h * 6).astype(int) % 6
    r = np.choose(i, [c + z, x, z, z, x, c + z])
    g = np.choose(i, [x, c + z, c + z, x, z, z])
    b = np.choose(i, [z, z, x, c + z, c + z, x])
    m = v - c
    return np.stack([r + m, g + m, b + m], -1)


def norm(v):
    return v / np.linalg.norm(v, axis=-1, keepdims=True)


# ---------------------------------------------------------------- camera
TIP_Y, BASE_Y = 1540 * SCALE, 4430 * SCALE
D = 3.4
F = (BASE_Y - TIP_Y) * D
CX, CY, CH = W / 2, (TIP_Y + BASE_Y) / 2, 0.5


def project(p):
    zc = D - p[..., 2]
    return CX + F * p[..., 0] / zc, CY - F * (p[..., 1] - CH) / zc, zc


PX = F / D  # pixels per unit near the axis


def R_env(y):
    return 0.335 * np.clip((1 - y) / 0.95, 0, 1) ** 0.92


# ---------------------------------------------------------------- geometry
UP = np.array([0.0, 1.0, 0.0])
seg_p0, seg_p1, seg_tip, seg_lvl = [], [], [], []  # axes that carry needles
wood_pts, wood_rad = [], []
light_pos = []


def polyline(start, d0, length, n, droop, curl_axis=None, curl=0.0, wobble=0.0):
    """Gently drooping, wobbling curve."""
    s = np.linspace(0, 1, n)[:, None]
    d0 = d0 / np.linalg.norm(d0)
    side = np.cross(d0, UP)
    if np.linalg.norm(side) < 1e-6:
        side = np.array([1.0, 0, 0])
    side /= np.linalg.norm(side)
    ph = rng.uniform(0, 6.28, 2)
    pts = (start + d0 * s * length - UP * droop * length * s ** 2
           + side * curl * length * s ** 2
           + side * wobble * length * np.sin(s * 7 + ph[0]) * s
           + UP * wobble * length * np.sin(s * 5 + ph[1]) * s)
    return pts


def add_axis(pts, tip_weight, lvl):
    seg_p0.append(pts[:-1])
    seg_p1.append(pts[1:])
    t = np.linspace(0, 1, len(pts))[1:]
    seg_tip.append(tip_weight * t)
    seg_lvl.append(np.full(len(pts) - 1, lvl))


levels = []
y = 0.055
while y < 0.975:
    levels.append(y)
    y += rng.uniform(0.017, 0.026) * (1 - 0.35 * y)
log("whorls", len(levels))

for y0 in levels:
    rel = (y0 - 0.05) / 0.93
    nb = int(rng.integers(3, 6) if rel > 0.8 else rng.integers(5, 9))
    th0 = rng.uniform(0, 2 * np.pi)
    for k in range(nb):
        th = th0 + 2 * np.pi * k / nb + rng.normal(0, 0.25)
        L = R_env(y0) * rng.uniform(0.72, 1.15) + 0.012
        elev = np.interp(rel, [0, 0.5, 1], [0.05, 0.25, 0.75]) + rng.normal(0, 0.08)
        hdir = np.array([np.sin(th), 0, np.cos(th)])
        d0 = hdir * np.cos(elev) + UP * np.sin(elev)
        droop = np.interp(rel, [0, 1], [0.32, 0.12]) * rng.uniform(0.7, 1.3)
        n = max(8, int(L * 70))
        bp = polyline(np.array([0, y0, 0]), d0, L, n, droop, curl=rng.normal(0, 0.12), wobble=0.03)
        add_axis(bp[n // 3:], 0.6, 0)
        wood_pts.append(bp)
        wood_rad.append(np.linspace(0.006, 0.0015, n) * (0.4 + 0.6 * L / 0.33))
        # twigs
        nt = int(6 + 34 * L / 0.33)
        tang = np.gradient(bp, axis=0)
        tang = norm(tang)
        for j in range(nt):
            s = rng.uniform(0.18, 0.97)
            i = min(n - 1, int(s * (n - 1)))
            T = tang[i]
            side = np.cross(T, UP)
            side /= np.linalg.norm(side) + 1e-9
            rot = rng.normal(0, 0.45)
            side = side * np.cos(rot) + np.cross(T, side) * np.sin(rot)
            sgn = 1 if j % 2 else -1
            ang = np.radians(rng.uniform(40, 62))
            dt = T * np.cos(ang) + sgn * side * np.sin(ang) + UP * rng.uniform(-0.05, 0.25)
            tl = min(0.11, 0.42 * L * (1 - s) ** 0.6 * rng.uniform(0.6, 1.2) + 0.018)
            tp = polyline(bp[i], dt, tl, 6, rng.uniform(0.15, 0.4), wobble=0.05)
            add_axis(tp, 1.0, 1)
            if tl > 0.045:
                ttang = norm(np.gradient(tp, axis=0))
                for q in range(int(tl / 0.018)):
                    u = rng.uniform(0.25, 0.85)
                    ii = int(u * 5)
                    T2 = ttang[ii]
                    sd = np.cross(T2, UP)
                    sd /= np.linalg.norm(sd) + 1e-9
                    d2 = T2 * 0.6 + (1 if q % 2 else -1) * sd * 0.8 + UP * 0.1
                    l2 = tl * (1 - u) * rng.uniform(0.4, 0.75) + 0.01
                    add_axis(polyline(tp[ii], d2, l2, 4, 0.2), 1.0, 2)
        # string lights wrap along the outer part of the branch
        nl = int(round(rng.poisson(8.5 * L / 0.33 + 0.8)))
        for _ in range(nl):
            s = rng.uniform(0.4, 1.02)
            i = min(n - 1, int(s * (n - 1)))
            light_pos.append(bp[i] + rng.normal(0, 0.012, 3) + UP * 0.008)

P0 = np.concatenate(seg_p0)
P1 = np.concatenate(seg_p1)
TIP = np.concatenate(seg_tip)
LVL = np.concatenate(seg_lvl)
log("segments", len(P0))

# top leader
leader = polyline(np.array([0, 0.93, 0]), np.array([0.01, 1, 0.02]), 0.085, 8, 0.0, wobble=0.02)
add_axis(leader, 1.0, 1)
P0 = np.concatenate([P0, leader[:-1]])
P1 = np.concatenate([P1, leader[1:]])
TIP = np.concatenate([TIP, np.linspace(0.3, 1, 7)])
LVL = np.concatenate([LVL, np.ones(7)])

# ---------------------------------------------------------------- lights
LP = np.array(light_pos)
LP = LP[LP[:, 1] < 0.985]
r = np.hypot(LP[:, 0], LP[:, 2])
LP = LP[r > 0.25 * R_env(LP[:, 1])]
lx, ly, lz = LP[:, 0], LP[:, 1], LP[:, 2]
h_norm = 2 * ly - 1  # the points file spans -1..1 in height
ang = np.arctan2(lx, lz)  # animation_utils::to_polar
LCOL = hsv((ang / np.pi + ANIM_TIME + h_norm * TWIST) / 2.0)
log("lights", len(LP))

# light field on a grid (no occlusion), for illuminating the needles
GX = np.linspace(-0.4, 0.4, 56)
GY = np.linspace(-0.02, 1.04, 72)
GZ = np.linspace(-0.4, 0.4, 56)
gx, gy, gz = np.meshgrid(GX, GY, GZ, indexing="ij")
G = np.stack([gx, gy, gz], -1).reshape(-1, 3)
field = np.zeros((len(G), 3), np.float32)
for i in range(0, len(LP), 64):
    d2 = ((G[:, None, :] - LP[None, i:i + 64, :]) ** 2).sum(-1)
    field += (1.0 / (d2 + 0.0005)) @ LCOL[i:i + 64]
field = field.reshape(len(GX), len(GY), len(GZ), 3)


def sample_field(p):
    fx = np.clip((p[:, 0] - GX[0]) / (GX[1] - GX[0]), 0, len(GX) - 1.001)
    fy = np.clip((p[:, 1] - GY[0]) / (GY[1] - GY[0]), 0, len(GY) - 1.001)
    fz = np.clip((p[:, 2] - GZ[0]) / (GZ[1] - GZ[0]), 0, len(GZ) - 1.001)
    ix, iy, iz = fx.astype(int), fy.astype(int), fz.astype(int)
    ax, ay, az = (fx - ix)[:, None], (fy - iy)[:, None], (fz - iz)[:, None]
    out = 0
    for dx in (0, 1):
        for dy in (0, 1):
            for dz in (0, 1):
                w = (ax if dx else 1 - ax) * (ay if dy else 1 - ay) * (az if dz else 1 - az)
                out = out + w * field[ix + dx, iy + dy, iz + dz]
    return out


# ---------------------------------------------------------------- needles
seglen = np.linalg.norm(P1 - P0, axis=1)
dens = np.where(LVL == 0, 1400, 2300)
cnt = rng.poisson(seglen * dens)
idx = np.repeat(np.arange(len(P0)), cnt)
N = len(idx)
log("needles", N)
t = rng.random(N)[:, None]
base = P0[idx] + (P1[idx] - P0[idx]) * t
Tn = norm(P1[idx] - P0[idx])
rnd = norm(rng.normal(size=(N, 3)))
perp = norm(rnd - Tn * (rnd * Tn).sum(1, keepdims=True))
ndir = norm(Tn * 0.6 + perp * 1.0 + UP * 0.3)
yb = base[:, 1]
nlen = rng.uniform(0.0068, 0.0098, N) * (0.8 + 0.25 * (1 - yb))
tipness = np.clip(TIP[idx] + (t[:, 0] - 0.5) * 0.1, 0, 1)

# albedo: dark spruce green, fresh light tips
alb_old = np.array([0.020, 0.060, 0.026])
alb_new = np.array([0.075, 0.18, 0.055])
mix = (tipness ** 3)[:, None] * rng.uniform(0.5, 1.0, (N, 1))
alb = alb_old * (1 - mix) + alb_new * mix
alb *= rng.uniform(0.7, 1.35, (N, 1))
alb[:, 2] *= rng.uniform(0.85, 1.4, N)  # a bit of blue spruce

rad = np.hypot(base[:, 0], base[:, 2])
radial = base * np.array([1, 0, 1])
radial = norm(radial + 1e-6)
nrm = norm(radial * 0.8 + ndir * 0.5 + UP * 0.35)
ao = 0.04 + 0.96 * np.clip(rad / (R_env(yb) + 0.02) * 1.08, 0, 1) ** 2.8
Ldir = norm(np.array([-0.45, 0.55, 0.75]))
lam = np.clip(nrm @ Ldir, 0, 1)
spec = np.clip(nrm @ norm(Ldir + np.array([0, 0, 1])), 0, 1) ** 12
moon = np.array([0.45, 0.55, 0.85])
bulb = sample_field(base)
bulb_scale = 0.75 / np.percentile(bulb.max(1), 80)
light_in = (0.04 * moon + 0.16 * moon * lam[:, None] + 0.2 * spec[:, None] * moon) * ao[:, None] \
    + bulb * bulb_scale * (0.15 + 0.85 * ao[:, None] ** 1.5)
ncol = alb * light_in * 2.0
ncol += bulb * bulb_scale * spec[:, None] * 0.05  # waxy glints of the coloured lights
log("needles shaded")

# ---------------------------------------------------------------- raster
zbuf = np.full(H * W, np.inf, np.float32)
cbuf = np.zeros((H * W, 3), np.float32)
K = 7
SPL = [(0, 0), (1, 0), (0, 1), (1, 1)] if SCALE > 0.6 else [(0, 0)]


def needle_points(sl):
    tt = np.linspace(0, 1, K)
    p = base[sl, None, :] + ndir[sl, None, :] * (nlen[sl, None, None] * tt[None, :, None])
    p[..., 1] -= (nlen[sl, None] * 0.12) * tt[None, :] ** 2
    shade = 0.75 + 0.45 * tt
    return p.reshape(-1, 3), (ncol[sl, None, :] * shade[None, :, None]).reshape(-1, 3)


def raster(p, col, store):
    xs, ys, zc = project(p)
    xi, yi = np.floor(xs).astype(np.int64), np.floor(ys).astype(np.int64)
    for ox, oy in SPL:
        x, y_ = xi + ox, yi + oy
        ok = (x >= 0) & (x < W) & (y_ >= 0) & (y_ < H)
        pix = y_[ok] * W + x[ok]
        if not store:
            np.minimum.at(zbuf, pix, zc[ok].astype(np.float32))
        else:
            win = zc[ok].astype(np.float32) <= zbuf[pix]
            cbuf[pix[win]] = col[ok][win]


# wood: trunk and branch bark
tr_y = np.linspace(-0.04, 0.6, 900)
tr_r = 0.022 * (1 - tr_y / 0.75) + 0.003
wp, wc = [], []
for P_, R_ in [(np.stack([np.zeros_like(tr_y), tr_y, np.zeros_like(tr_y)], 1), tr_r)] + list(zip(wood_pts, wood_rad)):
    # densify
    L = np.linalg.norm(P_[-1] - P_[0]) + 1e-9
    m = max(2, int(L * PX * 1.5))
    s = np.linspace(0, len(P_) - 1, m)
    i0 = np.minimum(s.astype(int), len(P_) - 2)
    f = (s - i0)[:, None]
    q = P_[i0] * (1 - f) + P_[i0 + 1] * f
    rr = R_[i0] * (1 - f[:, 0]) + R_[i0 + 1] * f[:, 0]
    na = 10
    a = np.linspace(0, 2 * np.pi, na, endpoint=False)
    T = norm(P_[-1] - P_[0])
    u = norm(np.cross(T, np.array([0.3, 0.1, 1.0])))
    v = np.cross(T, u)
    ring = np.cos(a)[:, None] * u + np.sin(a)[:, None] * v
    pts = q[:, None, :] + rr[:, None, None] * ring[None]
    sh = 0.5 + 0.5 * np.clip(ring @ norm(np.array([-0.5, 0.3, 1.0])), 0, 1)
    bark = np.array([0.075, 0.042, 0.022]) * (0.6 + 0.8 * rng.random((m, na, 1)))
    radp = np.hypot(q[:, 0], q[:, 2])
    aop = 0.15 + 0.85 * np.clip(radp / (R_env(q[:, 1]) + 0.03), 0, 1) ** 1.5
    c = bark * sh[None, :, None] * aop[:, None, None] * 1.4
    c = c + sample_field(q)[:, None, :] * bulb_scale * 0.03 * aop[:, None, None]
    wp.append(pts.reshape(-1, 3))
    wc.append(c.reshape(-1, 3))
WP, WC = np.concatenate(wp), np.concatenate(wc)
log("wood points", len(WP))

CH_N = 120000
for store in (False, True):
    raster(WP, WC, store)
    for i in range(0, N, CH_N):
        p, c = needle_points(slice(i, i + CH_N))
        raster(p, c, store)
    log("raster pass", store)

hit = np.isfinite(zbuf).reshape(H, W)
tree = cbuf.reshape(H, W, 3)
cov = gblur(hit.astype(np.float32), 0.7 * max(SCALE, 0.5))
tree = gblur(tree, 0.55 * max(SCALE, 0.5)) / np.maximum(gblur(hit.astype(np.float32), 0.55 * max(SCALE, 0.5)), 1e-3)[..., None]
tree = np.where(hit[..., None] | (cov[..., None] > 0), tree, 0)

# ---------------------------------------------------------------- background
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
v = yy / H
top = np.array([0.006, 0.008, 0.035])
mid = np.array([0.020, 0.010, 0.060])
bot = np.array([0.050, 0.012, 0.070])
bg = np.where(v[..., None] < 0.55, top + (mid - top) * (v / 0.55)[..., None],
              mid + (bot - mid) * ((v - 0.55) / 0.45)[..., None])
# warm halo behind the tree
d = np.hypot((xx - CX) / (0.42 * W), (yy - (TIP_Y + BASE_Y) * 0.55) / (0.42 * H))
bg += np.exp(-d ** 2 * 2.0)[..., None] * np.array([0.05, 0.025, 0.06])

# bokeh: out-of-focus lights in the distance
bok = np.zeros((H, W, 3), np.float32)
for _ in range(70):
    bx, by = rng.uniform(0, W), rng.uniform(0, H * 0.95)
    br = rng.uniform(15, 95) * SCALE
    hue = rng.random()
    col = hsv(np.array([hue]), 0.75, 1)[0] * rng.uniform(0.03, 0.11)
    x0, x1 = int(max(0, bx - br - 3)), int(min(W, bx + br + 3))
    y0, y1 = int(max(0, by - br - 3)), int(min(H, by + br + 3))
    if x1 <= x0 or y1 <= y0:
        continue
    dd = np.hypot(xx[y0:y1, x0:x1] - bx, yy[y0:y1, x0:x1] - by) / br
    disc = np.clip((1 - dd) * br * 0.5, 0, 1) * (0.7 + 0.3 * dd ** 4)
    bok[y0:y1, x0:x1] += disc[..., None] * col
bg += gblur(bok, 2.5 * SCALE)

# snowy ground
gy0 = BASE_Y + 40 * SCALE
hill = gy0 + 160 * SCALE * ((xx - CX) / (W * 0.6)) ** 2 + 18 * SCALE * np.sin(xx / (W * 0.09))
gnd = np.clip((yy - hill) / (6 * SCALE), 0, 1)
snow = np.array([0.13, 0.14, 0.24]) * (0.55 + 0.45 * np.exp(-((yy - hill) / (260 * SCALE)) ** 2))[..., None]
gl = np.exp(-(((xx - CX) / (0.33 * W)) ** 2) - ((yy - gy0) / (0.06 * H)) ** 2)
snow = snow + gl[..., None] * np.array([0.22, 0.12, 0.24])
img = bg * (1 - gnd[..., None]) + snow * gnd[..., None]

img = img * (1 - cov[..., None]) + tree * cov[..., None]
log("composited tree")

# ---------------------------------------------------------------- bulbs
lsx, lsy, lsz = project(LP)
core = np.zeros((H, W, 3), np.float32)
halo = np.zeros((H, W, 3), np.float32)
zb = zbuf.reshape(H, W)
cr = 5.5 * SCALE + 1.0
vis = np.zeros(len(LP))
for i in range(len(LP)):
    x0, y0 = int(lsx[i]), int(lsy[i])
    rr = int(cr * 1.6) + 1
    if not (rr <= x0 < W - rr and rr <= y0 < H - rr):
        continue
    patch = zb[y0 - rr:y0 + rr + 1, x0 - rr:x0 + rr + 1]
    vis[i] = np.mean(patch >= lsz[i] - 0.006)
order = np.argsort(-lsz)
for i in order:
    if vis[i] <= 0.02 and rng.random() > 0.5:
        continue
    x0, y0 = lsx[i], lsy[i]
    rr = int(cr * 4) + 2
    xa, xb = int(max(0, x0 - rr)), int(min(W, x0 + rr))
    ya, yb_ = int(max(0, y0 - rr)), int(min(H, y0 + rr))
    dd = np.hypot(xx[ya:yb_, xa:xb] - x0, yy[ya:yb_, xa:xb] - y0) / cr
    c = LCOL[i]
    hot = np.exp(-dd ** 2 * 1.6)[..., None] * (0.45 * c + 0.55) * 4.0
    rim = np.exp(-dd ** 2 * 0.3)[..., None] * c * 1.1
    core[ya:yb_, xa:xb] += (hot + rim) * vis[i]
    halo[int(np.clip(y0, 0, H - 1)), int(np.clip(x0, 0, W - 1))] += c * (0.25 + vis[i]) * 900 * SCALE ** 2
log("bulbs", int((vis > 0.02).sum()), "visible")

img = img + core
img += gblur(halo, 14 * SCALE) * 0.55
img += gblur(halo, 55 * SCALE) * 0.20
img += gblur(halo, 160 * SCALE) * 0.32
img += gblur(np.maximum(core - 1.0, 0), 6 * SCALE) * 0.5

# snow flakes, near and far
for n_, rmin, rmax, a_, blur in [(1600, 1.2, 3.0, 0.55, 0.6), (260, 3.5, 7.0, 0.5, 1.5), (40, 9, 16, 0.35, 5)]:
    fl = np.zeros((H, W), np.float32)
    for _ in range(n_):
        fx, fy = rng.uniform(0, W), rng.uniform(0, H)
        fr = rng.uniform(rmin, rmax) * SCALE + 0.6
        ri = int(fr) + 2
        xa, xb = int(max(0, fx - ri)), int(min(W, fx + ri + 1))
        ya, yb_ = int(max(0, fy - ri)), int(min(H, fy + ri + 1))
        if xb <= xa or yb_ <= ya:
            continue
        dd = np.hypot(xx[ya:yb_, xa:xb] - fx, yy[ya:yb_, xa:xb] - fy)
        fl[ya:yb_, xa:xb] = np.maximum(fl[ya:yb_, xa:xb], np.clip(fr - dd + 0.5, 0, 1) * rng.uniform(0.5, 1))
    fl = gblur(fl, blur * SCALE)
    img += fl[..., None] * a_ * np.array([0.85, 0.9, 1.0])

# ---------------------------------------------------------------- tone map
lum = img.max(-1, keepdims=True)
img = img + np.maximum(lum - 1.2, 0) * 0.25
k = 0.85
img = np.where(img < k, img, k + (1 - k) * (1 - np.exp(-(img - k) / (1 - k))))
out = np.clip(img, 0, 1) ** (1 / 2.2)
save_png(OUT, out)
np.save(OUT.replace(".png", "_tipxy.npy"), np.array([CX, TIP_Y, BASE_Y, W, H]))
log("saved", OUT, W, H)
