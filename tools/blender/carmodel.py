"""Shared Blender modeller for the stock car bodies.

A car is a dict of published dimensions and traced shape data (see cars.py). The body is a lofted cage of
cross-sections, smoothed with a subdivision surface and creased at the shoulder; the wheel arches are cut
with booleans and lined; lamps, grilles, intakes and plates are crisp strips ray-cast onto the body; the
glasshouse is its own creased loft. Everything is our own geometry, nothing third-party.

Model frame: x back from the front bumper, y left, z up from the ground, metres. The export flips x to the
game's frame (x forward from the front axle).
"""
import math
import struct

import bpy  # noqa: I001  (bpy must load before bmesh)
import bmesh
from mathutils import Vector
from mathutils.bvhtree import BVHTree

# Material classes, in the order the game reads them (crates/render/src/bodies.rs MODEL_CLASSES).
CLASSES = ["Paint", "Glass", "Soft", "Dark", "Grille", "Chrome", "Plate", "Under", "Head", "Tail", "Red", "Carbon", "Satin",
           "Caliper"]
PREVIEW = {
    "Paint": (0.62, 0.05, 0.06), "Glass": (0.2, 0.26, 0.34), "Soft": (0.075, 0.075, 0.085),
    "Dark": (0.09, 0.09, 0.1), "Grille": (0.035, 0.035, 0.04), "Chrome": (0.66, 0.68, 0.72),
    "Plate": (0.86, 0.86, 0.8), "Under": (0.05, 0.05, 0.055), "Head": (1.0, 0.96, 0.84),
    "Tail": (0.92, 0.1, 0.08), "Red": (0.85, 0.05, 0.07), "Carbon": (0.07, 0.07, 0.08), "Satin": (0.3, 0.31, 0.34),
    "Caliper": (0.95, 0.72, 0.08),
}


# Faceted look: subdivision levels for the body and glasshouse cages, and the angle under which neighbouring
# faces merge into one flat panel. Dev prefers flat panels (like the F1 body) to a smooth loft.
FACET_LEVELS = 0
FACET_ANGLE = 10.0


def mi(name):
    return CLASSES.index(name)


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    for c in CLASSES:
        m = bpy.data.materials.new(c)
        m.use_nodes = True
        bsdf = m.node_tree.nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = (*PREVIEW[c], 1.0)
        bsdf.inputs["Roughness"].default_value = 0.45
        if c in ("Head", "Tail", "Red"):
            bsdf.inputs["Emission Color"].default_value = (*PREVIEW[c], 1.0)
            bsdf.inputs["Emission Strength"].default_value = 1.0


def link(bm, name):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    for c in CLASSES:
        me.materials.append(bpy.data.materials[c])
    return ob


def apply_all(ob):
    bpy.context.view_layer.objects.active = ob
    for m in list(ob.modifiers):
        bpy.ops.object.modifier_apply(modifier=m.name)


def facet(ob, angle):
    """Merge nearly coplanar faces into flat panels and shade each panel flat (the F1 body's look)."""
    bm = bmesh.new()
    bm.from_mesh(ob.data)
    bmesh.ops.dissolve_limit(bm, angle_limit=math.radians(angle), verts=bm.verts, edges=bm.edges,
                             delimit={"MATERIAL"})
    bm.to_mesh(ob.data)
    bm.free()
    ob["flat"] = True


def subdivide(ob, levels):
    if levels <= 0:
        return
    m = ob.modifiers.new("sub", "SUBSURF")
    m.levels = m.render_levels = levels
    apply_all(ob)


def loft(rows_pts, name, crease_cols):
    """Close a tube through rings of points (each a full loop), cap the ends, crease chosen columns."""
    bm = bmesh.new()
    cl = bm.edges.layers.float.new("crease_edge")
    rows = [[bm.verts.new(Vector(p)) for p in r] for r in rows_pts]
    n = len(rows[0])
    for a, b in zip(rows, rows[1:]):
        for i in range(n):
            j = (i + 1) % n
            bm.faces.new([a[i], a[j], b[j], b[i]])
    bm.faces.new(list(reversed(rows[0])))
    bm.faces.new(rows[-1])
    for r0, r1 in zip(rows, rows[1:]):
        for c, w in crease_cols.items():
            for cc in {c, (n - c) % n}:
                e = bm.edges.get([r0[cc], r1[cc]])
                if e:
                    e[cl] = w
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return link(bm, name)


def mirror_loop(half):
    return half + [(x, -y, z) for (x, y, z) in reversed(half[1:-1])]


class Car:
    def __init__(self, d):
        self.d = d
        self.L, self.W, self.H = d["length"], d["width"], d["height"]
        self.HW = self.W / 2
        self.FA = d["front_overhang"]
        self.RA = self.FA + d["wheelbase"]
        self.TR = d["tyre_r"]

    # --- lower body ---------------------------------------------------------------------------------------
    def scoop(self, x):
        s = self.d.get("scoop")
        if not s:
            return 0.0
        a, b, amp = s
        if not a < x < b:
            return 0.0
        t = (x - a) / (b - a)
        return amp * math.sin(math.pi * t) * (1.2 - 0.4 * t)

    def ring(self, st):
        x, bot, side, belt, fend, top, ws, wb, wf = st
        hw = self.HW
        ws = ws - self.scoop(x)
        return mirror_loop([
            (x, 0.0, bot),
            (x, ws * hw * 0.86, bot),
            (x, ws * hw * 0.975, bot + 0.07),
            (x, ws * hw, side),
            (x, wb * hw * 1.005, belt - 0.035),
            (x, wb * hw, belt),
            (x, wf * hw, fend),
            (x, wf * hw * 0.55, (fend + top) / 2 + 0.004),
            (x, 0.0, top),
        ])

    def body(self):
        ob = loft([self.ring(s) for s in self.d["body"]], "body", {5: 0.85})
        subdivide(ob, self.d.get("body_levels", FACET_LEVELS))
        r = self.TR + self.d.get("arch_gap", 0.045)
        # Each arch is cut from the outside in only as far as the wheel reaches, so a low bonnet or boot
        # between the wings is never holed.
        y_in = self.HW * self.d.get("liner_in", 0.6)
        depth = self.HW + 0.2 - y_in
        for x in (self.FA, self.RA):
            for sd in (1, -1):
                bpy.ops.mesh.primitive_cylinder_add(vertices=48, radius=r, depth=depth,
                                                    location=(x, sd * (y_in + depth / 2), self.TR + 0.01),
                                                    rotation=(math.pi / 2, 0, 0))
                cut = bpy.context.active_object
                m = ob.modifiers.new("arch", "BOOLEAN")
                m.object, m.operation, m.solver = cut, "DIFFERENCE", "EXACT"
                apply_all(ob)
                bpy.data.objects.remove(cut)
        for p in ob.data.polygons:
            if p.normal.z < -0.6:
                p.material_index = mi("Under")
        facet(ob, self.d.get("facet", FACET_ANGLE))
        return ob

    def liners(self):
        r = self.TR + self.d.get("arch_gap", 0.045)
        out = []
        for x in (self.FA, self.RA):
            bm = bmesh.new()
            zc = self.TR + 0.01
            for sd in (1, -1):
                vs = []
                for k in range(25):
                    a = math.pi * k / 24
                    px, pz = x + r * math.cos(a), zc + r * math.sin(a)
                    vs.append((bm.verts.new((px, sd * self.HW * self.d.get("liner_in", 0.6), pz)), bm.verts.new((px, sd * self.HW * 1.01, pz))))
                for (a0, a1), (b0, b1) in zip(vs, vs[1:]):
                    bm.faces.new([a0, a1, b1, b0]).material_index = mi("Under")
                bm.faces.new([v[0] for v in vs]).material_index = mi("Under")
            out.append(link(bm, "liner"))
        return out

    # --- glasshouse ---------------------------------------------------------------------------------------
    def roof_at(self, x):
        cab = self.d["cabin"]
        for a, b in zip(cab, cab[1:]):
            if a[0] <= x <= b[0]:
                t = (x - a[0]) / (b[0] - a[0])
                return a[2] + (b[2] - a[2]) * t, a[1] + (b[1] - a[1]) * t
        return cab[-1][2], cab[-1][1]

    def cabin(self):
        hw = self.HW
        rows = []
        for x, base, roof, bw, rw in self.d["cabin"]:
            rows.append(mirror_loop([
                (x, 0.0, base - 0.03),
                (x, bw * hw, base - 0.03),
                (x, bw * hw * 0.985, base + 0.02),
                (x, rw * hw, roof - 0.03),
                (x, rw * hw * 0.82, roof),
                (x, 0.0, roof + 0.008),
            ]))
        ob = loft(rows, "cabin", {1: 1.0, 2: 1.0, 3: 0.8})
        subdivide(ob, self.d.get("body_levels", FACET_LEVELS))
        cab = self.d["cabin"]
        g = self.d["glass"]
        roof_cls, pillar = g.get("roof", "Paint"), g.get("pillar", "Dark")
        ws_end = cab[1][0]
        sx0, sx1 = g["side"]
        for p in ob.data.polygons:
            c, n = p.center, p.normal
            roof_z, base_z = self.roof_at(c.x)
            cls = roof_cls
            if c.z < base_z + 0.015:
                cls = "Paint"
            elif c.x < ws_end - 0.01:
                cls = "Glass" if abs(n.y) < 0.55 else pillar
                if c.x < cab[0][0] + 0.03:
                    cls = "Paint"
            elif abs(n.y) > 0.45 and sx0 < c.x < sx1 and c.z < roof_z - 0.055:
                cls = "Glass"
            elif "rear" in g and g["rear"][0] < c.x < g["rear"][1] and n.x > 0.2 and abs(n.y) < 0.6:
                cls = "Glass"
            elif abs(n.y) > 0.45 and roof_cls != "Paint":
                cls = pillar if pillar != "Dark" else roof_cls
            p.material_index = mi(cls)
        facet(ob, self.d.get("facet", FACET_ANGLE))
        return ob

    # --- details ------------------------------------------------------------------------------------------
    def decal(self, target, outline, direction, cls, offset=0.005, rows=4, n=28, reach=0.7):
        bm_t = bmesh.new()
        bm_t.from_mesh(target.data)
        tree = BVHTree.FromBMesh(bm_t)
        d = Vector(direction).normalized()
        bm = bmesh.new()
        grid, normals = [], {}
        for i in range(n + 1):
            a, b = outline(i / n)
            row = []
            for k in range(rows + 1):
                p0 = a.lerp(b, k / rows)
                hit = tree.ray_cast(p0 - d * 6.0, d)
                # A ray that slips past the body (through an arch, say) and lands far away is dropped.
                if hit[0] is None or abs((hit[0] - p0).dot(d)) > reach:
                    row.append(None)
                    continue
                v = bm.verts.new(hit[0] + hit[1] * offset)
                normals[v] = hit[1]
                row.append(v)
            grid.append(row)
        for r0, r1 in zip(grid, grid[1:]):
            for k in range(rows):
                q = [r0[k], r0[k + 1], r1[k + 1], r1[k]]
                if None in q:
                    continue
                f = bm.faces.new(q)
                f.material_index = mi(cls)
                f.normal_update()
                if f.normal.dot(sum((normals[v] for v in q), Vector())) < 0:
                    f.normal_flip()
        bm_t.free()
        return link(bm, cls.lower())

    @staticmethod
    def almond(y0, y1, lo0, lo1, hi0, hi1, plane, pinch, axis="x"):
        """A strip from y0 to y1 (or x0 to x1 for side pieces) between two straight height lines that pinch
        towards the ends by `pinch` (0 = square ends)."""
        def f(t):
            u = y0 + (y1 - y0) * t
            o = math.sin(math.pi * min(1.0, max(0.0, t))) ** pinch if pinch > 0 else 1.0
            if callable(lo0):
                lo, hi = lo0(t), hi0(t)
            else:
                lo, hi = lo0 + (lo1 - lo0) * t, hi0 + (hi1 - hi0) * t
            mid = (lo + hi) / 2
            z0, z1 = mid - (mid - lo) * o, mid + (hi - mid) * o
            if axis == "x":
                return Vector((plane, u, z0)), Vector((plane, u, z1))
            return Vector((u, plane, z0)), Vector((u, plane, z1))
        return f

    @staticmethod
    def curve(pts):
        """A smooth height line through (t, z) control points, t from the strip's start to its end."""
        def z(t):
            t = min(1.0, max(0.0, t))
            for (ta, za), (tb, zb) in zip(pts, pts[1:]):
                if t <= tb:
                    k = (t - ta) / max(1e-6, tb - ta)
                    k = k * k * (3 - 2 * k)
                    return za + (zb - za) * k
            return pts[-1][1]
        return z

    def details(self, body):
        parts = []
        hw = self.HW
        for item in self.d["pieces"]:
            kind, cls = item["at"], item["cls"]
            y0, y1 = item.get("y", (0, 0))
            if "shape" in item:
                # Traced outline: low and high edges as control points, mirrored for the far-side piece.
                lp, hp = item["shape"]
                lo = (self.curve(lp), None)
                hi = (self.curve(hp), None)
            else:
                lo, hi = item["z"]
                lo = lo if isinstance(lo, tuple) else (lo, lo)
                hi = hi if isinstance(hi, tuple) else (hi, hi)
            pinch = item.get("pinch", 0.0)
            dz = item.get("dz", 0.0)
            sides = (1, -1) if item.get("pair", True) and kind != "side" else (1,)
            if kind == "side":
                x0, x1 = item["x"]
                for sd in (1, -1):
                    f = self.almond(x0, x1, lo[0], lo[1], hi[0], hi[1], sd * self.HW, pinch, axis="y")
                    parts += self.dress(body, f, (0, -sd, 0), item)
                continue
            for sd in sides:
                if not item.get("pair", True):
                    a, b = -y1 * hw, y1 * hw
                else:
                    a, b = sd * y0 * hw, sd * y1 * hw
                # The ray passes through the strip at x = px, so a sloping ray lands where it is meant to.
                if kind == "front":
                    f = self.almond(a, b, lo[0], lo[1], hi[0], hi[1], item.get("px", 0.12), pinch)
                    parts += self.dress(body, f, (1, 0, dz), item)
                else:
                    f = self.almond(a, b, lo[0], lo[1], hi[0], hi[1], self.L - item.get("px", 0.12), pinch)
                    parts += self.dress(body, f, (-1, 0, dz), item)
        return parts

    @staticmethod
    def sub(f, t0, t1, v0, v1, pinch=0.0):
        """Part of a strip: t0..t1 along it, v0..v1 across it (0 = low edge, 1 = high edge), optionally with
        pinched ends so it reads as a rounded unit."""
        def g(t):
            a, b = f(t0 + (t1 - t0) * t)
            o = math.sin(math.pi * min(1.0, max(0.0, t))) ** pinch if pinch > 0 else 1.0
            vm = (v0 + v1) / 2
            h = (v1 - v0) / 2 * o
            return a.lerp(b, vm - h), a.lerp(b, vm + h)
        return g

    def dress(self, body, f, d, item):
        """A piece and its detail: a lamp gets a smoked housing, a light strip and lamp units; a grille gets
        a surround and a mesh or slats."""
        off = item.get("off", 0.005)
        lamp, grille = item.get("lamp"), item.get("grille")
        if lamp:
            # Smoked bezel, then the silver reflector bowl behind the lens.
            out = [self.decal(body, f, d, "Dark", offset=off)]
            out.append(self.decal(body, self.sub(f, 0.03, 0.97, 0.14, 0.86, 0.15), d, "Satin", offset=off + 0.002))
            edge, t0, t1 = lamp.get("drl", ("top", 0.0, 1.0))
            v0, v1 = (0.74, 0.95) if edge == "top" else (0.05, 0.26) if edge == "bottom" else (0.4, 0.6)
            out.append(self.decal(body, self.sub(f, t0, t1, v0, v1, 0.3), d, item["cls"], offset=off + 0.004))
            n, ua, ub, w = lamp.get("units", (0, 0.3, 0.7, 0.1))
            uv0, uv1 = lamp.get("unit_v", (0.24, 0.6) if edge == "top" else (0.4, 0.76))
            for k in range(n):
                tc = ua + (ub - ua) * (k + 0.5) / n
                w2 = w * 0.65
                g = self.sub(f, tc - w2, tc + w2, uv0, uv1, 0.6)
                out.append(self.decal(body, g, d, item["cls"], offset=off + 0.004, rows=3, n=8))
            return out
        if grille:
            surround = grille.get("surround")
            out = []
            if surround:
                out.append(self.decal(body, f, d, surround, offset=off))
                out.append(self.decal(body, self.sub(f, 0.025, 0.975, 0.1, 0.9, 0.05), d, "Grille", offset=off + 0.003))
            else:
                out.append(self.decal(body, f, d, "Grille", offset=off))
            kind = grille.get("pattern", ("none",))
            hi = off + 0.006
            if kind[0] == "mesh":
                nx, ny = kind[1], kind[2]
                for i in range(nx):
                    for j in range(ny):
                        if (i + j) % 2:
                            continue
                        g = self.sub(f, (i + 0.15) / nx, (i + 0.85) / nx, 0.12 + 0.76 * (j + 0.15) / ny,
                                     0.12 + 0.76 * (j + 0.85) / ny)
                        out.append(self.decal(body, g, d, grille.get("cell", "Satin"), offset=hi, rows=1, n=2))
            elif kind[0] == "hslats":
                for k in range(kind[1]):
                    v = 0.12 + 0.76 * (k + 1) / (kind[1] + 1)
                    g = self.sub(f, 0.04, 0.96, v - 0.07, v + 0.07)
                    out.append(self.decal(body, g, d, kind[2], offset=hi, rows=1))
            elif kind[0] == "vslats":
                for k in range(kind[1]):
                    t = 0.06 + 0.88 * (k + 0.5) / kind[1]
                    g = self.sub(f, t - 0.012, t + 0.012, 0.14, 0.86)
                    out.append(self.decal(body, g, d, kind[2], offset=hi, rows=4, n=2))
            return out
        return [self.decal(body, f, d, item["cls"], offset=off)]

    def extras(self):
        objs = []
        mx, mz = self.d["mirror"]
        for sd in (1, -1):
            bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, radius=1,
                                                 location=(mx, sd * (self.HW * 0.93 + 0.035), mz))
            m = bpy.context.active_object
            m.scale = (0.06, 0.065, 0.038)
            bpy.ops.object.transform_apply(scale=True)
            for p in m.data.polygons:
                p.material_index = mi("Paint") if p.center.x < mx - 0.03 else mi("Dark")
            objs.append(m)
        # Exhausts and boxes (stock wings, lips) are kit pieces now (kit.py), so upgrades can replace them.
        for y, z, r in ([] if "kit" in self.d else self.d.get("exhausts", [])):
            bpy.ops.mesh.primitive_cylinder_add(vertices=10, radius=r, depth=0.14,
                                                location=(self.L - 0.04, y, z), rotation=(0, math.pi / 2, 0))
            p = bpy.context.active_object
            bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
            for f in p.data.polygons:
                f.material_index = mi("Chrome") if abs(f.normal.x) < 0.5 else mi("Under")
            objs.append(p)
        for (x0, x1), (y0, y1), (z0, z1), cls in ([] if "kit" in self.d else self.d.get("boxes", [])):
            bpy.ops.mesh.primitive_cube_add(size=1, location=((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2))
            b = bpy.context.active_object
            b.scale = (x1 - x0, y1 - y0, z1 - z0)
            bpy.ops.object.transform_apply(scale=True)
            for f in b.data.polygons:
                f.material_index = mi(cls)
            objs.append(b)
        for o in objs:
            for c in CLASSES:
                o.data.materials.append(bpy.data.materials[c])
        return objs

    def build(self):
        reset()
        b = self.body()
        return [b, self.cabin()] + self.details(b) + self.liners() + self.extras()

    # --- export and preview -------------------------------------------------------------------------------
    def export(self, parts, path):
        """u32 vertex count, u32 index count; per vertex 3 i16 position in mm (game frame), 3 i8 normal,
        u8 class; then u16 indices. Normals are split over creases sharper than 40 degrees and between classes."""
        verts, idx = [], []
        for ob in parts:
            me = ob.data
            me.set_sharp_from_angle(angle=math.radians(40))
            me.calc_loop_triangles()
            flat = bool(ob.get("flat"))
            cache = {}
            for lt in me.loop_triangles:
                cls = me.polygons[lt.polygon_index].material_index
                for j, li in enumerate(lt.loops):
                    v = me.loops[li].vertex_index
                    n = me.polygons[lt.polygon_index].normal if flat else lt.split_normals[j]
                    key = (v, cls, round(n[0], 2), round(n[1], 2), round(n[2], 2))
                    if key not in cache:
                        p = me.vertices[v].co
                        cache[key] = len(verts)
                        verts.append(((self.FA - p.x, p.y, p.z), (-n[0], n[1], n[2]), cls))
                    idx.append(cache[key])
        assert len(verts) < 65536
        with open(path, "wb") as f:
            f.write(struct.pack("<II", len(verts), len(idx)))
            for p, n, c in verts:
                f.write(struct.pack("<3h", *(round(k * 1000) for k in p)))
                f.write(struct.pack("<3bB", *(max(-127, min(127, round(k * 127))) for k in n), c))
            f.write(struct.pack(f"<{len(idx)}H", *idx))
        return len(verts), len(idx) // 3

    def preview(self, out_dir, tag, track=0.0, views=("side", "front", "qf", "qr")):
        for x in (self.FA, self.RA):
            for sd in (1, -1):
                bpy.ops.mesh.primitive_cylinder_add(vertices=40, radius=self.TR, depth=0.22,
                                                    location=(x, sd * (self.HW - 0.13 + track), self.TR),
                                                    rotation=(math.pi / 2, 0, 0))
                bpy.context.active_object.data.materials.append(bpy.data.materials["Soft"])
        scene = bpy.context.scene
        scene.render.engine = "CYCLES"
        scene.cycles.device = "CPU"
        scene.cycles.samples = 10
        scene.cycles.use_denoising = False
        scene.render.resolution_x, scene.render.resolution_y = 800, 400
        scene.world = bpy.data.worlds.new("w")
        scene.world.use_nodes = True
        bg = scene.world.node_tree.nodes["Background"]
        bg.inputs[0].default_value = (0.55, 0.6, 0.7, 1)
        bg.inputs[1].default_value = 0.9
        sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
        sun.data.energy = 3.5
        sun.rotation_euler = (math.radians(40), math.radians(15), math.radians(-30))
        scene.collection.objects.link(sun)
        cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
        scene.collection.objects.link(cam)
        scene.camera = cam
        cx = self.L / 2
        cam.data.type = "ORTHO"
        for k, (loc, rot, s) in {
            "side": ((cx, -12, 0.65), (math.pi / 2, 0, 0), self.L * 1.12),
            "front": ((-12, 0, 0.65), (math.pi / 2, 0, -math.pi / 2), self.W * 1.35),
        }.items():
            if k not in views:
                continue
            cam.location, cam.rotation_euler, cam.data.ortho_scale = loc, rot, s
            scene.render.filepath = f"{out_dir}/{tag}-{k}.png"
            bpy.ops.render.render(write_still=True)
        cam.data.type = "PERSP"
        cam.data.lens = 50
        for k, pos in {"qf": (-3.3, -4.8, 2.1), "qr": (self.L + 3.1, -4.6, 2.1)}.items():
            if k not in views:
                continue
            cam.location = pos
            cam.rotation_euler = (Vector((cx, 0, 0.6)) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
            scene.render.filepath = f"{out_dir}/{tag}-{k}.png"
            bpy.ops.render.render(write_still=True)
