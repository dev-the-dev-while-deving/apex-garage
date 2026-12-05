"""Model the MX-5 (ND2) body in Blender and export it for the game.

Run: python3 tools/blender/mx5.py [out.mesh] [preview_dir]
Needs the `bpy` module (pip install bpy). Everything is built from published dimensions
(length 3915, width 1735, height 1230, wheelbase 2310 mm, 205/45R17 tyres) and side, front and rear
proportions traced from photos. No third-party model is used.

Frame: x back from the front bumper, y left, z up from the ground, metres.
"""
import math
import sys

import bpy  # noqa: I001  (bpy must load before bmesh)
import bmesh
from mathutils import Vector

L, W, H = 3.915, 1.735, 1.23
HW = W / 2
FA, RA = 0.79, 0.79 + 2.31  # axles, m back from the bumper
TYRE_R = 0.308

# Material classes, in the order the game reads them.
CLASSES = ["Paint", "Glass", "Soft", "Dark", "Grille", "Chrome", "Plate", "Under", "Head", "Tail", "Red"]
PREVIEW = {
    "Paint": (0.62, 0.05, 0.06), "Glass": (0.2, 0.26, 0.34), "Soft": (0.075, 0.075, 0.085),
    "Dark": (0.09, 0.09, 0.1), "Grille": (0.035, 0.035, 0.04), "Chrome": (0.66, 0.68, 0.72),
    "Plate": (0.86, 0.86, 0.8), "Under": (0.05, 0.05, 0.055), "Head": (1.0, 0.96, 0.84),
    "Tail": (0.92, 0.1, 0.08), "Red": (0.85, 0.05, 0.07),
}


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    for c in CLASSES:
        m = bpy.data.materials.new(c)
        m.diffuse_color = (*PREVIEW[c], 1.0)
        m.use_nodes = True
        bsdf = m.node_tree.nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = (*PREVIEW[c], 1.0)
        bsdf.inputs["Roughness"].default_value = 0.45
        if c in ("Head", "Tail", "Red"):
            bsdf.inputs["Emission Color"].default_value = (*PREVIEW[c], 1.0)
            bsdf.inputs["Emission Strength"].default_value = 1.0


def mat_index(name):
    return CLASSES.index(name)


def link(bm, name):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    for c in CLASSES:
        me.materials.append(bpy.data.materials[c])
    return ob


# Lower body stations: x, bottom, widest-point z, shoulder z, wing-top z, centre-top z,
# then half-width shares at the widest point, the shoulder and the wing top.
BODY = [
    (0.000, 0.30, 0.38, 0.46, 0.49, 0.49, 0.40, 0.34, 0.28),
    (0.030, 0.21, 0.37, 0.52, 0.57, 0.555, 0.68, 0.62, 0.52),
    (0.100, 0.17, 0.37, 0.59, 0.665, 0.605, 0.86, 0.82, 0.70),
    (0.240, 0.155, 0.38, 0.645, 0.725, 0.64, 0.955, 0.925, 0.80),
    (0.480, 0.145, 0.39, 0.68, 0.770, 0.655, 0.995, 0.965, 0.84),
    (0.790, 0.14, 0.40, 0.70, 0.795, 0.675, 1.000, 0.970, 0.84),
    (1.080, 0.14, 0.40, 0.715, 0.765, 0.715, 0.990, 0.955, 0.82),
    (1.400, 0.14, 0.40, 0.76, 0.79, 0.78, 0.970, 0.940, 0.82),
    (1.700, 0.14, 0.40, 0.80, 0.82, 0.835, 0.955, 0.930, 0.84),
    (1.900, 0.14, 0.405, 0.805, 0.822, 0.832, 0.952, 0.925, 0.85),
    (2.100, 0.14, 0.41, 0.81, 0.825, 0.83, 0.950, 0.920, 0.86),
    (2.350, 0.145, 0.415, 0.82, 0.84, 0.838, 0.962, 0.935, 0.87),
    (2.550, 0.15, 0.42, 0.83, 0.85, 0.845, 0.975, 0.945, 0.88),
    (2.780, 0.155, 0.43, 0.845, 0.87, 0.857, 0.990, 0.957, 0.88),
    (3.000, 0.16, 0.44, 0.86, 0.885, 0.87, 1.000, 0.965, 0.88),
    (3.330, 0.18, 0.46, 0.87, 0.89, 0.88, 0.985, 0.945, 0.85),
    (3.600, 0.21, 0.47, 0.855, 0.87, 0.87, 0.930, 0.880, 0.78),
    (3.790, 0.26, 0.48, 0.81, 0.835, 0.84, 0.820, 0.760, 0.66),
    (3.890, 0.31, 0.49, 0.74, 0.77, 0.78, 0.640, 0.570, 0.48),
    (3.915, 0.36, 0.50, 0.66, 0.70, 0.71, 0.420, 0.360, 0.30),
]


def scoop(x):
    """How far the flank between the wheels is drawn in under the shoulder (the ND's side sweep)."""
    a, b = FA + 0.45, RA - 0.35
    if not a < x < b:
        return 0.0
    t = (x - a) / (b - a)
    return 0.045 * math.sin(math.pi * t) * (1.2 - 0.4 * t)


def ring(st):
    """One cross-section, left half from the bottom centre round to the top centre."""
    x, bot, side, belt, fend, top, ws, wb, wf = st
    ws = ws - scoop(x)
    return [
        (x, 0.0, bot),
        (x, ws * HW * 0.86, bot),
        (x, ws * HW * 0.975, bot + 0.07),
        (x, ws * HW, side),
        (x, wb * HW * 1.005, belt - 0.035),
        (x, wb * HW, belt),
        (x, wf * HW, fend),
        (x, wf * HW * 0.55, (fend + top) / 2 + 0.004),
        (x, 0.0, top),
    ]


CREASE_COLS = {5: 0.85}  # the shoulder line stays crisp


def loft(stations, ring_fn, name, crease_cols, cap=True):
    bm = bmesh.new()
    cl = bm.edges.layers.float.new("crease_edge")
    rows = []
    for st in stations:
        half = ring_fn(st)
        full = half + [(x, -y, z) for (x, y, z) in reversed(half[1:-1])]
        rows.append([bm.verts.new(Vector(p)) for p in full])
    n = len(rows[0])
    nh = (n + 2) // 2
    for a, b in zip(rows, rows[1:]):
        for i in range(n):
            j = (i + 1) % n
            f = bm.faces.new([a[i], a[j], b[j], b[i]])
    if cap:
        bm.faces.new(list(reversed(rows[0])))
        bm.faces.new(rows[-1])
    bm.verts.ensure_lookup_table()
    # Creases along chosen columns (and their mirror).
    for r0, r1 in zip(rows, rows[1:]):
        for c, w in crease_cols.items():
            for cc in {c, (n - c) % n}:
                e = bm.edges.get([r0[cc], r1[cc]])
                if e:
                    e[cl] = w
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return link(bm, name)


def subdivide(ob, levels):
    m = ob.modifiers.new("sub", "SUBSURF")
    m.levels = levels
    m.render_levels = levels
    apply_all(ob)


def apply_all(ob):
    bpy.context.view_layer.objects.active = ob
    for m in list(ob.modifiers):
        bpy.ops.object.modifier_apply(modifier=m.name)


def arch_cut(ob, x, r, depth):
    bpy.ops.mesh.primitive_cylinder_add(vertices=48, radius=r, depth=depth, location=(x, 0, TYRE_R + 0.01),
                                        rotation=(math.pi / 2, 0, 0))
    cut = bpy.context.active_object
    m = ob.modifiers.new("arch", "BOOLEAN")
    m.object = cut
    m.operation = "DIFFERENCE"
    m.solver = "EXACT"
    apply_all(ob)
    bpy.data.objects.remove(cut)


def arch_liner(x, r, y_in, y_out):
    """Dark half-tube inside a wheel arch so you never see into the body."""
    bm = bmesh.new()
    seg = 24
    zc = TYRE_R + 0.01
    for sd in (1, -1):
        verts = []
        for k in range(seg + 1):
            a = math.pi * k / seg
            px, pz = x + r * math.cos(a), zc + r * math.sin(a)
            verts.append((bm.verts.new((px, sd * y_in, pz)), bm.verts.new((px, sd * y_out, pz))))
        for (a0, a1), (b0, b1) in zip(verts, verts[1:]):
            f = bm.faces.new([a0, a1, b1, b0])
            f.material_index = mat_index("Under")
        # inner wall
        f = bm.faces.new([v[0] for v in verts])
        f.material_index = mat_index("Under")
    return link(bm, "liner")


def paint_faces(ob, test, cls, push=0.0):
    """Give the faces whose centre passes `test` a class and push them along their normal (negative recesses)."""
    me = ob.data
    bm = bmesh.new()
    bm.from_mesh(me)
    sel = [f for f in bm.faces if test(f.calc_center_median(), f.normal)]
    for f in sel:
        f.material_index = mat_index(cls)
    if push and sel:
        r = bmesh.ops.inset_region(bm, faces=sel, thickness=0.006, depth=push)
        for f in r["faces"]:
            f.material_index = mat_index("Dark")
    bm.to_mesh(me)
    bm.free()


def body():
    ob = loft(BODY, ring, "body", CREASE_COLS)
    subdivide(ob, 2)
    for x in (FA, RA):
        arch_cut(ob, x, TYRE_R + 0.045, W + 0.2)
    return ob


def decal(target, outline, direction, cls, name, offset=0.005, rows=4):
    """A crisp piece laid on the body: `outline(t)` gives the two edge points (a, b) of a strip in the view plane
    for t in 0..1; each point is ray-cast onto `target` along `direction` and lifted `offset` off the surface."""
    from mathutils.bvhtree import BVHTree
    bm_t = bmesh.new()
    bm_t.from_mesh(target.data)
    tree = BVHTree.FromBMesh(bm_t)
    d = Vector(direction).normalized()
    bm = bmesh.new()
    n = 28
    grid = []
    normals = {}
    for i in range(n + 1):
        a, b = outline(i / n)
        row = []
        for k in range(rows + 1):
            p2 = a.lerp(b, k / rows)
            hit = tree.ray_cast(p2 - d * 5.0, d)
            if hit[0] is None:
                row.append(None)
                continue
            v = bm.verts.new(hit[0] - d * offset + hit[1] * offset)
            normals[v] = hit[1]
            row.append(v)
        grid.append(row)
    for r0, r1 in zip(grid, grid[1:]):
        for k in range(rows):
            q = [r0[k], r0[k + 1], r1[k + 1], r1[k]]
            if None in q:
                continue
            f = bm.faces.new(q)
            f.material_index = mat_index(cls)
            f.normal_update()
            if f.normal.dot(sum((normals[v] for v in q), Vector())) < 0:
                f.normal_flip()
    bm_t.free()
    return link(bm, name)


def smooth01(t):
    return t * t * (3 - 2 * t)


def almond(y0, y1, z_lo, z_hi, plane_x, pinch=0.25):
    """Front or rear view strip from y0 to y1 between two height curves that pinch at the ends."""
    def f(t):
        y = y0 + (y1 - y0) * t
        open_ = math.sin(math.pi * min(1.0, max(0.0, t))) ** pinch
        lo, hi = z_lo(t), z_hi(t)
        mid = (lo + hi) / 2
        return Vector((plane_x, y, mid - (mid - lo) * open_)), Vector((plane_x, y, mid + (hi - mid) * open_))
    return f


def details(body):
    parts = []
    for sd in (1, -1):
        # Slim headlamps over the corners of the mouth, rising outward.
        head = almond(sd * 0.40 * HW, sd * 0.97 * HW, lambda t: 0.555 + 0.045 * t, lambda t: 0.600 + 0.075 * t ** 0.8, -1, 0.35)
        parts.append(decal(body, head, (1, 0, -0.08), "Head", "head"))
        # Round-cornered tail lamps on the rear corners.
        tail = almond(sd * 0.45 * HW, sd * 0.99 * HW, lambda t: 0.705 + 0.01 * t, lambda t: 0.800 - 0.012 * t, 5, 0.3)
        parts.append(decal(body, tail, (-1, 0, -0.05), "Tail", "tail"))
    # The big mouth: a rounded trapezoid, wider at the top.
    def mouth(t):
        yt = -0.60 * HW + 1.20 * HW * t
        yb = -0.50 * HW + 1.00 * HW * t
        e = math.sin(math.pi * t) ** 0.15
        return Vector((-1, yb, 0.19 + (1 - e) * 0.1)), Vector((-1, yt, 0.43 - (1 - e) * 0.05))
    parts.append(decal(body, mouth, (1, 0, 0), "Grille", "mouth"))
    def plate(t):
        y = -0.26 + 0.52 * t
        return Vector((5, y, 0.555)), Vector((5, y, 0.665))
    parts.append(decal(body, plate, (-1, 0, 0), "Plate", "plate"))
    def valance(t):
        y = -0.80 * HW + 1.6 * HW * t
        return Vector((5, y, 0.24)), Vector((5, y, 0.37))
    parts.append(decal(body, valance, (-1, 0, 0), "Dark", "valance", offset=0.003))
    return parts


# Glasshouse stations: x, base z, roof z, base half-width share, roof half-width share.
CABIN = [
    (1.640, 0.830, 0.840, 0.88, 0.86),
    (2.070, 0.830, 1.210, 0.88, 0.63),
    (2.260, 0.830, 1.228, 0.88, 0.635),
    (2.520, 0.845, 1.195, 0.90, 0.63),
    (2.790, 0.862, 1.030, 0.90, 0.60),
    (2.950, 0.872, 0.885, 0.89, 0.58),
]


def cabin_ring(st):
    x, base, roof, bw, rw = st
    return [
        (x, 0.0, base - 0.02),
        (x, bw * HW, base - 0.02),
        (x, bw * HW * 0.985, base + 0.02),
        (x, rw * HW, roof - 0.03),
        (x, rw * HW * 0.82, roof),
        (x, 0.0, roof + 0.008),
    ]


def cabin():
    ob = loft(CABIN, cabin_ring, "cabin", {1: 1.0, 2: 1.0, 3: 0.8})
    subdivide(ob, 2)
    me = ob.data
    for p in me.polygons:
        c, n = p.center, p.normal
        if c.z < 0.85:
            p.material_index = mat_index("Paint")
        elif c.x < 2.05:
            # Windscreen, framed by the black A-pillars.
            p.material_index = mat_index("Glass") if abs(n.y) < 0.55 else mat_index("Dark")
            if c.x < 1.66 and abs(n.y) < 0.55:
                p.material_index = mat_index("Dark")
        elif abs(n.y) > 0.5 and c.x < 2.56 and c.z < 1.17:
            p.material_index = mat_index("Glass")
        else:
            p.material_index = mat_index("Soft")
    return ob


def mirror_and_pipes():
    objs = []
    for sd in (1, -1):
        bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, radius=1,
                                             location=(1.88, sd * (HW * 0.90 + 0.075), 0.875))
        m = bpy.context.active_object
        m.scale = (0.065, 0.075, 0.04)
        bpy.ops.object.transform_apply(scale=True)
        for p in m.data.polygons:
            p.material_index = mat_index("Paint") if p.center.x < 1.85 else mat_index("Dark")
        objs.append(m)
        bpy.ops.mesh.primitive_cylinder_add(vertices=10, radius=0.045, depth=0.12,
                                            location=(3.88, sd * 0.50, 0.25), rotation=(0, math.pi / 2, 0))
        p = bpy.context.active_object
        for f in p.data.polygons:
            f.material_index = mat_index("Chrome") if abs(f.normal.x) < 0.5 else mat_index("Under")
        objs.append(p)
    for o in objs:
        for c in CLASSES:
            o.data.materials.append(bpy.data.materials[c])
    return objs


def build():
    reset()
    b = body()
    parts = [b, cabin()] + details(b) + [arch_liner(x, TYRE_R + 0.045, HW * 0.55, HW * 1.01) for x in (FA, RA)]
    parts += mirror_and_pipes()
    return parts


def sharp_normals(me, angle=math.radians(38)):
    """Split normals: smooth over gentle curves, sharp over creases and between classes."""
    me.set_sharp_from_angle(angle=angle)
    for e in me.edges:
        pass
    me.shade_smooth(keep_sharp_edges=True)


def export(parts, path):
    """Binary: u32 vertex count, u32 index count, then per vertex 3 f32 pos (game frame: x forward from the
    front axle, y left, z up from the ground), 3 i8 normal, u8 class; then u32 indices."""
    import struct
    verts, idx = [], []
    for ob in parts:
        me = ob.data
        me.set_sharp_from_angle(angle=math.radians(40))
        me.calc_loop_triangles()
        # Material boundaries are always sharp.
        cache = {}
        for lt in me.loop_triangles:
            cls = me.polygons[lt.polygon_index].material_index
            for li in lt.loops:
                v = me.loops[li].vertex_index
                n = lt.split_normals[list(lt.loops).index(li)]
                key = (ob.name, v, cls, round(n[0], 2), round(n[1], 2), round(n[2], 2))
                if key not in cache:
                    p = me.vertices[v].co
                    cache[key] = len(verts)
                    verts.append(((FA - p.x, p.y, p.z), tuple(n), cls))
                idx.append(cache[key])
    with open(path, "wb") as f:
        f.write(struct.pack("<II", len(verts), len(idx)))
        for (p, n, c) in verts:
            f.write(struct.pack("<3f", *p))
            f.write(struct.pack("<3bB", *(max(-127, min(127, round(-n[0] * 127 if i == 0 else n[i] * 127))) for i in range(3)), c))
        f.write(struct.pack(f"<{len(idx)}I", *idx))
    return len(verts), len(idx) // 3


def preview(parts, out_dir):
    for x in (FA, RA):
        for sd in (1, -1):
            bpy.ops.mesh.primitive_cylinder_add(vertices=40, radius=TYRE_R, depth=0.205,
                                                location=(x, sd * (0.75 - 0.0), TYRE_R), rotation=(math.pi / 2, 0, 0))
            t = bpy.context.active_object
            t.data.materials.append(bpy.data.materials["Soft"])
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 12
    scene.cycles.use_denoising = False
    scene.render.resolution_x, scene.render.resolution_y = 1000, 500
    scene.world = bpy.data.worlds.new("w")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.55, 0.6, 0.7, 1)
    scene.world.node_tree.nodes["Background"].inputs[1].default_value = 0.9
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy = 3.5
    sun.rotation_euler = (math.radians(40), math.radians(15), math.radians(-30))
    scene.collection.objects.link(sun)
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
    scene.collection.objects.link(cam)
    scene.camera = cam
    cam.data.type = "ORTHO"
    cx = L / 2
    views = {
        "side": ((cx, -12, 0.6), (math.pi / 2, 0, 0), 4.4),
        "front": ((-12, 0, 0.6), (math.pi / 2, 0, -math.pi / 2), 2.4),
        "rear": ((L + 12, 0, 0.6), (math.pi / 2, 0, math.pi / 2), 2.4),
        "top": ((cx, 0, 12), (0, 0, 0), 4.4),
    }
    for k, (loc, rot, s) in views.items():
        cam.location, cam.rotation_euler, cam.data.ortho_scale = loc, rot, s
        scene.render.filepath = f"{out_dir}/{k}.png"
        bpy.ops.render.render(write_still=True)
    cam.data.type = "PERSP"
    cam.data.lens = 50
    for k, pos in {"q_front": (-3.2, -4.6, 2.0), "q_rear": (L + 3.0, -4.4, 2.0)}.items():
        cam.location = pos
        d = Vector((cx, 0, 0.55)) - Vector(pos)
        cam.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = f"{out_dir}/{k}.png"
        bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else "mx5.mesh"
    parts = build()
    nv, nt = export(parts, out)
    print(f"exported {nv} vertices, {nt} triangles to {out}")
    if len(sys.argv) > 2:
        preview(parts, sys.argv[2])
