import numpy as np, math
from PIL import Image, ImageDraw, ImageFont
from scipy import ndimage
from skimage.graph import MCP_Geometric
KW, KH = 220.0, 160.0          # km
W, H = 880, 640                 # 250 m pixels
PX = KW / W
rng = np.random.default_rng(7)
ys, xs = np.mgrid[0:H, 0:W]; kx, ky = xs * PX, ys * PX
def vnoise(cell, seed):
    r = np.random.default_rng(seed); gh, gw = int(H / cell) + 3, int(W / cell) + 3; g = r.random((gh, gw))
    X, Y = xs / cell, ys / cell; x0, y0 = X.astype(int), Y.astype(int); fx, fy = X - x0, Y - y0
    sx, sy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    a = g[y0, x0] * (1 - sx) + g[y0, x0 + 1] * sx; b = g[y0 + 1, x0] * (1 - sx) + g[y0 + 1, x0 + 1] * sx
    return a * (1 - sy) + b * sy
def fbm(cell, seed, octs=6):
    t = np.zeros((H, W)); amp = 1; tot = 0
    for o in range(octs):
        t += amp * vnoise(max(1.5, cell / 2 ** o), seed + o * 31); tot += amp; amp *= 0.55
    return t / tot - 0.5
# ---------- land: two lobes, warped coast with headlands, bays, a fjord, islands ----------
wx, wy = fbm(90, 11) * 34, fbm(90, 12) * 34
X, Y = kx + wx, ky + wy
e = np.minimum(((X - 80) / 70) ** 2 + ((Y - 86) / 62) ** 2, ((X - 160) / 54) ** 2 + ((Y - 70) / 52) ** 2)
e = np.minimum(e, ((X - 120) / 30) ** 2 + ((Y - 66) / 30) ** 2)
coast = e + fbm(40, 13) * 0.7 + fbm(10, 14) * 0.18
land = coast < 1.0
land &= ~((((kx - 20) / 11) ** 2 + ((ky - 96) / 13) ** 2) + fbm(8, 15) * 0.6 < 1)       # Lumen Bay
land &= ~((((kx - 118) / 7) ** 2 + ((ky - 152) / 15) ** 2) + fbm(8, 16) * 0.6 < 1)      # delta mouth
fj = np.abs(ky - (40 + (kx - 185) * 0.6) - fbm(14, 17) * 10) < 1.3
land &= ~(fj & (kx > 182))                                                              # NE fjord
for (cx, cy, r) in [(205, 128, 7.5), (191, 141, 3.5), (214, 141, 3), (40, 152, 4.2), (29, 160, 2.5), (12, 60, 3), (150, 154, 2.2), (60, 8, 2.2)]:
    land |= np.hypot(kx - cx, ky - cy) + fbm(6, int(cx * 7 + cy)) * 6 < r
lab, n = ndimage.label(land); sizes = ndimage.sum(land, lab, range(1, n + 1))
land = np.isin(lab, [i + 1 for i, s in enumerate(sizes) if s > 40])
R = [('LUMEN BAY', (36, 96), 'city'), ('IRONHAVEN', (176, 46), 'city'), ('CASTELMOOR', (66, 70), 'oldtown'),
 ('SUNVALE', (82, 104), 'vine'), ('GREENMARCH', (56, 128), 'farm'), ('GOLDFIELD', (100, 128), 'wheat'),
 ('NORTHWOOD', (40, 52), 'forest'), ('PINEWATER', (104, 52), 'forest'), ('HIGHSPIRE', (132, 36), 'alpine'),
 ('FROSTMARK', (98, 18), 'tundra'), ('REDMESA', (146, 92), 'canyon'), ('GLASS FLATS', (168, 108), 'salt'),
 ('DUNEHOLM', (136, 128), 'dunes'), ('REEDMOUTH', (116, 140), 'marsh'), ('GULL CLIFFS', (56, 28), 'coast'),
 ('VERDANCE', (196, 84), 'jungle'), ('EMBER ISLE', (205, 128), 'volcano'), ('STONEBACK', (114, 80), 'hills'),
 ('SALTWIND COAST', (26, 128), 'beach'), ('ASHGROVE', (170, 18), 'birch'), ('TERRACE HILLS', (190, 62), 'terrace'),
 ('LANTERN KEYS', (38, 152), 'beach')]
COL = {'city': (78, 78, 96), 'oldtown': (112, 100, 78), 'vine': (104, 110, 52), 'farm': (86, 122, 56), 'wheat': (168, 146, 74),
 'forest': (36, 84, 48), 'alpine': (112, 116, 120), 'tundra': (146, 152, 150), 'canyon': (164, 86, 50), 'salt': (214, 212, 200),
 'dunes': (206, 172, 108), 'marsh': (62, 104, 84), 'coast': (106, 124, 78), 'jungle': (26, 100, 54), 'volcano': (60, 40, 36),
 'hills': (100, 120, 66), 'beach': (150, 150, 96), 'birch': (118, 134, 92), 'terrace': (90, 134, 64)}
LIFT = {'alpine': 1.8, 'tundra': 0.8, 'canyon': 0.7, 'volcano': 1.4, 'forest': 0.45, 'vine': 0.35, 'oldtown': 0.3,
 'coast': 0.5, 'hills': 0.75, 'terrace': 0.8, 'jungle': 0.55, 'birch': 0.4, 'city': 0.05, 'farm': 0.12, 'wheat': 0.1,
 'salt': 0.02, 'dunes': 0.15, 'marsh': 0.0, 'beach': 0.08}
# lands: warped Voronoi so borders wander
rx, ry = fbm(35, 21) * 26, fbm(35, 22) * 26
best = np.full((H, W), 1e9); region = np.zeros((H, W), int)
for i, (_, (cx, cy), _) in enumerate(R):
    d = np.hypot(kx + rx - cx, ky + ry - cy); m = d < best; best[m] = d[m]; region[m] = i
kinds = [k for _, _, k in R]
lift = ndimage.gaussian_filter(np.array([LIFT[k] for k in kinds])[region], 14)
inland = ndimage.distance_transform_edt(land) * PX
ridge = 1 - np.abs(fbm(26, 31) * 2); ridge = ridge ** 3
rough = np.clip((lift - 0.3) / 0.6, 0, 1)
elev = np.where(land, 0.03 + np.minimum(inland, 25) / 25 * 0.18 + lift * (0.45 + rough * 0.9 * ridge + 0.35 * fbm(30, 32) + 0.1 * fbm(8, 33)), -0.2)
vr = np.hypot(kx - 205, ky - 127)
elev += np.where(vr < 7, (1 - vr / 7) * 1.6, 0) * land
elev = np.where(land, np.maximum(elev, 0.01), elev)
# canyons: terrace the mesa country
can = ndimage.gaussian_filter((np.array(kinds)[region] == 'canyon').astype(float), 4)
elev = elev * (1 - can) + np.floor(elev * 6) / 6 * can
# ---------- rivers: least-cost descent from springs to the sea, following valleys ----------
sea = ~land
cost_r = np.exp(ndimage.gaussian_filter(elev, 3) * 14) + 3.0 * (fbm(12, 51) + 0.5) ** 2
cost_r[sea] = 0.01
springs = [(130, 30), (98, 22), (108, 44), (176, 72), (150, 40), (44, 46), (60, 20), (88, 70), (190, 74), (160, 62), (70, 50), (120, 92)]
rivers = []
for k, (sx_, sy_) in enumerate(springs):
    m = MCP_Geometric(cost_r[::2, ::2])
    sea_pts = np.argwhere(sea[::2, ::2])
    cs, tb = m.find_costs([(int(sy_ / PX / 2), int(sx_ / PX / 2))])
    tgt = sea_pts[np.argmin(cs[sea_pts[:, 0], sea_pts[:, 1]])]
    p = np.array(m.traceback(tuple(tgt))) * 2
    rivers.append(p)
    for (a, b) in zip(p, p[1:]):
        for t in (0.5,):
            q = ((a + b) * t).astype(int)

riv = np.zeros((H, W), bool)
for p in rivers:
    for (a, b) in p: riv[a, b] = True
river_w = ndimage.binary_dilation(ndimage.binary_closing(riv, iterations=2), iterations=1) & land
# lakes: basins in the hills
lakes = np.zeros((H, W), bool)
for (cx, cy, r) in [(104, 48, 4.5), (112, 60, 2.6), (44, 48, 2.6), (98, 24, 3), (150, 60, 3.2), (70, 86, 1.8), (82, 40, 2), (160, 30, 2.2), (130, 62, 1.6)]:
    lakes |= (np.hypot(kx - cx, ky - cy) + fbm(5, int(cx * 3 + cy)) * 4 < r) & land
water = sea | lakes | river_w
# ---------- colour ----------
base = np.array([COL[k] for k in kinds], float)[region]
base = np.stack([ndimage.gaussian_filter(base[..., c], 6) for c in range(3)], -1)
tex = fbm(3, 41)[..., None] * 40 + fbm(14, 42)[..., None] * 30
img = base + tex
gy, gx = np.gradient(ndimage.gaussian_filter(elev, 1.2))
shade = np.clip(1 + (gy * 0.6 - gx * 0.9) * 70, 0.6, 1.45)
img = img * shade[..., None]
snow = land & (ndimage.gaussian_filter(elev, 1.5) > 1.2 + fbm(20, 43) * 0.3)
img[snow] = (np.array([230, 236, 242]) * shade[snow, None] * 0.95)
near = land & (ndimage.distance_transform_edt(land) * PX < 0.9 + fbm(9, 44) * 1.2)
steep = np.hypot(gx, gy) > 0.012
south = ky > 95
beachland = np.isin(np.array(kinds)[region], ['beach', 'jungle', 'dunes', 'marsh', 'city', 'farm', 'wheat']) | south
img[near & beachland & ~steep] = (222, 204, 150)
cliff = near & (~beachland | steep) & (elev > 0.12)
img[cliff] = img[cliff] * 0.55
seadist = ndimage.distance_transform_edt(sea) * PX
shallow = np.clip(1 - seadist / 6, 0, 1)[..., None]
seacol = np.array([16, 34, 74]) * (1 - shallow) + np.array([40, 110, 150]) * shallow + fbm(4, 45)[..., None] * 10
img[sea] = seacol[sea]
foam = sea & (seadist < 0.35)
img[foam] = (150, 190, 200)
img[lakes] = (40, 86, 136)
# cities: dense grey urban patches
for (cx, cy, r) in [(36, 96, 6.5), (176, 46, 5.5), (66, 70, 2.4)]:
    u = land & ~water & (np.hypot(kx - cx, ky - cy) + fbm(4, int(cx)) * 3 < r)
    img[u] = (96, 94, 104) + fbm(1.5, int(cy))[u][:, None] * 50
im = Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))
# ---------- road network: least-cost paths over the land, reusing roads already built ----------
CW, CH = W // 2, H // 2
def down(a): return a[::2, ::2]
slope = np.hypot(*np.gradient(ndimage.gaussian_filter(elev, 1)))
cost = 1 + down(slope) * 900 + down(elev) * 2.5
cost[down(lakes | river_w)] += 25        # bridges cost
cost[down(sea)] = 4000
built = np.zeros((CH, CW), float)
def route(a, b, reuse=0.45):
    c = cost * (1 - reuse * np.clip(built, 0, 1))
    m = MCP_Geometric(c)
    s = (int(a[1] / PX / 2), int(a[0] / PX / 2)); t = (int(b[1] / PX / 2), int(b[0] / PX / 2))
    m.find_costs([s], [t])
    return np.array(m.traceback(t))
def smooth(p, k=3):
    if len(p) < 2 * k + 2: return p.astype(float)
    q = p.astype(float).copy()
    for _ in range(3):
        q[1:-1] = (q[:-2] + q[1:-1] + q[2:]) / 3
    return q
roads = []   # (path cells (row, col) in cost grid, kind)
def add(a, b, kind, reuse=0.45):
    p = route(a, b, reuse)
    built[tuple(p.T)] = 1
    roads.append((smooth(p), kind))
def onland(x, y):
    i, j = int(y / PX), int(x / PX)
    return 0 <= i < H and 0 <= j < W and land[i, j] and not water[i, j]
# towns and hamlets
towns, hamlets = [], []
for i, (name, (cx, cy), k) in enumerate(R):
    nt = {'city': 0, 'tundra': 1, 'salt': 1, 'dunes': 1, 'volcano': 1, 'alpine': 2, 'marsh': 2}.get(k, 3)
    for _ in range(nt):
        for _ in range(60):
            x, y = cx + rng.normal(0, 9), cy + rng.normal(0, 9)
            if onland(x, y) and region[int(y / PX), int(x / PX)] == i and all(math.hypot(x - a, y - b) > 8 for a, b, *_ in towns):
                towns.append((x, y, k)); break
for _ in range(4000):
    x, y = rng.uniform(4, KW - 4), rng.uniform(4, KH - 4)
    if onland(x, y) and elev[int(y / PX), int(x / PX)] < 1.0 and all(math.hypot(x - a, y - b) > 4.2 for a, b, *_ in towns + hamlets) and len(hamlets) < 170:
        hamlets.append((x, y, kinds[region[int(y / PX), int(x / PX)]]))
cities = [(36, 96), (176, 46)]
# motorways
for pts in [[(36, 96), (66, 70), (104, 60), (150, 50), (176, 46)], [(36, 96), (62, 118), (100, 126), (138, 118), (164, 98), (180, 70), (176, 46)],
            [(66, 70), (82, 104), (100, 126)], [(176, 46), (170, 18)], [(36, 96), (40, 52)]]:
    for a, b in zip(pts, pts[1:]): add(a, b, 'mw', 0.2)
add((130, 56), (140, 30), 'pass', 0.0); add((140, 30), (98, 18), 'pass', 0.0)
# main roads: spanning tree + loops among towns
nodes = cities + [(66, 70)] + [(t[0], t[1]) for t in towns]
N = len(nodes)
E = sorted((math.dist(nodes[i], nodes[j]), i, j) for i in range(N) for j in range(i + 1, N) if math.dist(nodes[i], nodes[j]) < 30)
par = list(range(N))
def f(x):
    while par[x] != x: par[x] = par[par[x]]; x = par[x]
    return x
extra = 0
for c, i, j in E:
    if f(i) != f(j): par[f(i)] = f(j); add(nodes[i], nodes[j], 'main')
    elif c < 20 and extra < N * 0.7: extra += 1; add(nodes[i], nodes[j], 'main')
# lanes: each hamlet to its two nearest settlements
allp = nodes + [(h[0], h[1]) for h in hamlets]
for h in hamlets:
    ds = sorted((math.dist(h[:2], q), q) for q in allp if q != h[:2])
    add(h[:2], ds[0][1], 'lane', 0.6)
    if ds[1][0] < 9 and rng.random() < 0.6: add(h[:2], ds[1][1], 'lane', 0.6)
# trails: dirt tracks to viewpoints, along beaches, through forests, desert and mountains
icons = [(48, 102, 'CIRCUIT'), (65, 140, 'DRAG STRIP'), (60, 21, 'LIGHTHOUSE'), (134, 26, 'SUMMIT PASS'), (18, 104, 'PORT'),
 (186, 52, 'DOCKS'), (68, 73, 'CASTLE'), (168, 112, 'TOP SPEED RUN'), (205, 131, 'CRATER'), (104, 56, 'CABINS'),
 (146, 96, 'ARCHES'), (118, 146, 'BRIDGES'), (82, 108, 'VINE ROWS'), (100, 132, 'WINDMILLS'), (198, 90, 'WATERFALL'),
 (190, 64, 'RICE TERRACES'), (98, 28, 'GLACIER'), (24, 132, 'SURF BEACH'), (194, 122, 'CAUSEWAY'), (36, 156, 'BEACH HUTS'),
 (112, 84, 'VIADUCT'), (170, 22, 'SAWMILL'), (150, 64, 'DAM')]
trail_pts = [(x, y) for x, y, _ in icons if onland(x, y)]
for _ in range(90):
    for _ in range(50):
        x, y = rng.uniform(4, KW - 4), rng.uniform(4, KH - 4)
        if onland(x, y) and kinds[region[int(y / PX), int(x / PX)]] in ('forest', 'alpine', 'tundra', 'dunes', 'salt', 'canyon', 'jungle', 'coast', 'beach', 'volcano', 'birch', 'hills', 'marsh'):
            trail_pts.append((x, y)); break
for p in trail_pts:
    ds = sorted((math.dist(p, q), q) for q in allp + trail_pts if q != p)
    add(p, ds[0][1], 'trail', 0.3)
    if rng.random() < 0.5: add(p, ds[1][1], 'trail', 0.3)
# causeway to the volcano isle
cw = [(184, 106), (195, 118), (203, 124)]
print('roads', len(roads), 'towns', len(towns), 'hamlets', len(hamlets), 'trails', len(trail_pts))
# ---------- draw ----------
S = 2
big = im.resize((W * S, H * S), Image.NEAREST); D = ImageDraw.Draw(big)
def P(p): return [(c * 2 * S + S, r * 2 * S + S) for r, c in p]
STY = {'trail': ((196, 150, 100), 2, True), 'lane': ((206, 182, 136), 2, False), 'main': ((240, 214, 160), 3, False),
       'pass': ((255, 150, 80), 3, False), 'mw': ((255, 228, 150), 5, False)}
for p in rivers:
    q = smooth(p // 2)
    D.line([(c * 2 * S + S, r * 2 * S + S) for r, c in q], fill=(52, 104, 156), width=3)
for kind in ['trail', 'lane', 'main', 'pass', 'mw']:
    col, w, dash = STY[kind]
    for p, k in roads:
        if k != kind: continue
        pts = P(p)
        if kind in ('mw', 'main', 'pass'):
            D.line(pts, fill=(30, 26, 22), width=w + 2)
        if dash:
            for i in range(0, len(pts) - 1, 3):
                D.line(pts[i:i + 2], fill=col, width=w)
        else:
            D.line(pts, fill=col, width=w)
cwp = [(x / PX * S, y / PX * S) for x, y in cw]
D.line(cwp, fill=(30, 26, 22), width=7); D.line(cwp, fill=(255, 228, 150), width=5)
F = ImageFont.truetype('/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-ExtraBold.ttf', 17)
f = ImageFont.truetype('/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Bold.ttf', 12)
def label(x, y, t, font, col=(255, 236, 200)):
    X, Y = x / PX * S, y / PX * S; w = D.textlength(t, font=font)
    for dx, dy in [(-1, 0), (1, 0), (0, -1), (0, 1), (2, 2)]:
        D.text((X - w / 2 + dx, Y + dy), t, font=font, fill=(0, 0, 0))
    D.text((X - w / 2, Y), t, font=font, fill=col)
# circuit and drag strip
X0, Y0 = 48 / PX * S, 106 / PX * S
D.ellipse([X0 - 26, Y0 - 14, X0 + 26, Y0 + 14], outline=(0, 0, 0), width=5); D.ellipse([X0 - 26, Y0 - 14, X0 + 26, Y0 + 14], outline=(255, 110, 110), width=3)
D.line([(60 / PX * S, 138 / PX * S), (72 / PX * S, 138 / PX * S)], fill=(255, 110, 110), width=4)
for (x, y, k) in hamlets:
    X, Y = x / PX * S, y / PX * S; D.rectangle([X - 2, Y - 2, X + 2, Y + 2], fill=(200, 184, 150), outline=(0, 0, 0))
for (x, y, k) in towns:
    X, Y = x / PX * S, y / PX * S; D.rectangle([X - 4, Y - 4, X + 4, Y + 4], fill=(240, 222, 182), outline=(0, 0, 0))
for (x, y) in cities:
    X, Y = x / PX * S, y / PX * S; D.rectangle([X - 7, Y - 7, X + 7, Y + 7], fill=(255, 210, 140), outline=(0, 0, 0), width=2)
for x, y, t in icons:
    X, Y = x / PX * S, y / PX * S; D.rectangle([X - 4, Y - 4, X + 4, Y + 4], fill=(255, 140, 80), outline=(0, 0, 0))
    label(x, y + 1.0, t, f, (236, 236, 236))
for name, (cx, cy), k in R:
    label(cx, cy - (10 if k == 'city' else 6), name, F)
L = [((255, 228, 150), 'MOTORWAYS'), ((255, 150, 80), 'MOUNTAIN PASS'), ((240, 214, 160), 'MAIN ROADS'), ((206, 182, 136), 'LANES TO EVERY VILLAGE'),
     ((196, 150, 100), "DIRT TRACKS + TRAILS"), ((52, 104, 156), 'RIVERS + LAKES'), ((255, 110, 110), 'CIRCUIT / DRAG STRIP'),
     ((255, 210, 140), 'CITY'), ((240, 222, 182), 'TOWN'), ((200, 184, 150), 'VILLAGE'), ((255, 140, 80), 'PLACE TO FIND')]
bx, by = W * S - 300, H * S - 24 - len(L) * 20
D.rectangle([bx, by, W * S - 12, H * S - 10], fill=(10, 12, 18), outline=(80, 88, 110))
for i, (c, t) in enumerate(L):
    y0 = by + 10 + i * 20; D.rectangle([bx + 12, y0 + 3, bx + 40, y0 + 11], fill=c); D.text((bx + 50, y0 - 1), t, font=f, fill=(230, 230, 230))
D.line([24, H * S - 30, 24 + 20 / PX * S, H * S - 30], fill=(255, 255, 255), width=3); D.text((24, H * S - 52), '20 KM', font=f, fill=(255, 255, 255))
nkm = sum(len(p) for p, _ in roads) * PX * 2
D.text((18, 14), f'THE NEW WORLD  ·  ABOUT 220 x 160 KM  ·  2 CITIES, {len(towns)} TOWNS, {len(hamlets)} VILLAGES  ·  22 LANDS  ·  ~{int(nkm/100)*100} KM OF ROADS AND TRACKS', font=F, fill=(255, 236, 200))
big.save('/mnt/project-files/new-world/3-new-world-map.png'); print(big.size, int(nkm))
