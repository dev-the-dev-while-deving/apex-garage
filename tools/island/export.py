import numpy as np, runpy, sys
g = runpy.run_path('map3.py')
land, region, elev, lakes = g['land'], g['region'], g['elev'], g['lakes']
H, W = land.shape
f = 4  # 250 m -> 1 km
h, w = H // f, W // f
L = land[:h*f, :w*f].reshape(h, f, w, f).mean(axis=(1, 3)) > 0.5
K = lakes[:h*f, :w*f].reshape(h, f, w, f).mean(axis=(1, 3)) > 0.5
E_ = elev[:h*f, :w*f].reshape(h, f, w, f).mean(axis=(1, 3))
R = region[::f, ::f][:h, :w]
code = np.where(L, np.where(K, 254, R), 255).astype(np.uint8)
m = np.clip(np.where(L, E_ * 1300, 0), 0, 4000).astype(np.uint16)
with open(sys.argv[1], 'wb') as o:
    o.write(np.array([w, h], np.uint16).tobytes()); o.write(code.tobytes()); o.write(m.tobytes())
print(w, h, code.nbytes + m.nbytes, int(m.max()), (code < 254).mean())
towns = g['towns']; reg = g['region']; PX = g['PX']
with open(sys.argv[1], 'ab') as o:
    o.write(np.array([len(towns)], np.uint16).tobytes())
    for x, y, _ in towns:
        o.write(np.array([round(x * 100), round(y * 100)], np.uint16).tobytes())
        o.write(np.array([reg[int(y / PX), int(x / PX)]], np.uint8).tobytes())
print('towns', len(towns))
