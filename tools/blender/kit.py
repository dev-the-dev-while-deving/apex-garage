"""Upgrade pieces for the stock cars: wings, splitters, diffusers, skirts, arch flares, bonnets and exhausts.

Each car lists its kit in cars.py (`kit=`): piece name -> (builder, options). Builders shape the piece around
the car's own modelled body (found by ray casts), so a wing stands on that car's boot and a splitter follows
that car's bumper. Each piece exports as its own mesh (crates/render/assets/kit/<car>-<piece>.mesh) in the
same frame and format as the body, and the game draws the pieces a car's fitted upgrades name.

Model frame as in carmodel.py: x back from the front bumper, y left, z up from the ground, metres.
"""
import math

import bpy  # noqa: I001
import bmesh
from mathutils import Vector
from mathutils.bvhtree import BVHTree

from carmodel import CLASSES, link, mi


class Kit:
    def __init__(self, car, body, cabin=None):
        self.car = car
        bm = bmesh.new()
        bm.from_mesh(body.data)
        self.tree = BVHTree.FromBMesh(bm)
        self.body = body
        self.cabin_tree = None
        if cabin is not None:
            bc = bmesh.new()
            bc.from_mesh(cabin.data)
            self.cabin_tree = BVHTree.FromBMesh(bc)

    # --- probing the body ---------------------------------------------------------------------------------
    def hit(self, origin, direction):
        h = self.tree.ray_cast(Vector(origin), Vector(direction).normalized())
        return h[0]

    def top(self, x, y):
        """Height of the body's upper surface at (x, y)."""
        h = self.hit((x, y, 3.0), (0, 0, -1))
        return h.z if h else None

    def under(self, x, y):
        h = self.hit((x, y, -1.0), (0, 0, 1))
        return h.z if h else None

    def nose(self, y, z):
        """x of the front surface at (y, z)."""
        h = self.hit((-2.0, y, z), (1, 0, 0))
        return h.x if h else None

    def tail(self, y, z):
        h = self.hit((self.car.L + 2.0, y, z), (-1, 0, 0))
        return h.x if h else None

    def side(self, x, z):
        """Half-width of the body at (x, z)."""
        h = self.hit((x, 3.0, z), (0, -1, 0))
        return h.y if h else None

    # --- primitives ---------------------------------------------------------------------------------------
    @staticmethod
    def prism(bm, outline, y0, y1, cls, skew=None):
        """Extrude a closed (x, z) outline across y from y0 to y1. `skew(y)` shifts the outline by (dx, dz)."""
        def at(y):
            dx, dz = skew(y) if skew else (0.0, 0.0)
            return [bm.verts.new((x + dx, y, z + dz)) for x, z in outline]
        a, b = at(y0), at(y1)
        n = len(outline)
        for i in range(n):
            j = (i + 1) % n
            bm.faces.new([a[i], a[j], b[j], b[i]]).material_index = mi(cls)
        bm.faces.new(list(reversed(a))).material_index = mi(cls)
        bm.faces.new(b).material_index = mi(cls)

    @staticmethod
    def loft_y(bm, rows, cls, cap=True):
        """Join rows of points (each an open or closed loop at one y) into a surface."""
        vs = [[bm.verts.new(p) for p in r] for r in rows]
        n = len(rows[0])
        for a, b in zip(vs, vs[1:]):
            for i in range(n):
                j = (i + 1) % n
                bm.faces.new([a[i], a[j], b[j], b[i]]).material_index = mi(cls)
        if cap:
            bm.faces.new(list(reversed(vs[0]))).material_index = mi(cls)
            bm.faces.new(vs[-1]).material_index = mi(cls)

    @staticmethod
    def airfoil(chord, thick, camber, angle, n=10):
        """An inverted wing section (downforce), leading edge at the origin, trailing edge raised by `angle`
        (radians). Closed (x, z) loop."""
        up, lo = [], []
        for k in range(n + 1):
            t = 0.5 - 0.5 * math.cos(math.pi * k / n)
            yt = 5 * thick * (0.2969 * math.sqrt(t) - 0.126 * t - 0.3516 * t * t + 0.2843 * t ** 3 - 0.1036 * t ** 4)
            yc = -camber * 4 * t * (1 - t)
            up.append((t, yc + yt))
            lo.append((t, yc - yt))
        loop = up + list(reversed(lo[1:-1]))
        c, s = math.cos(angle), math.sin(angle)
        return [(chord * (x * c - z * s), chord * (x * s + z * c)) for x, z in loop]

    def strip(self, bm, line, prof, cls):
        """Sweep an (across, up) profile along a line of (point, across-direction) pairs."""
        rows = []
        for p, d in line:
            d = Vector(d).normalized()
            rows.append([p + d * a + Vector((0, 0, u)) for a, u in prof])
        self.loft_y(bm, rows, cls, cap=True)

    def finish(self, bm, name):
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        ob = link(bm, name)
        return ob

    # --- pieces -------------------------------------------------------------------------------------------
    def wing(self, x=None, chord=0.26, span=0.92, rise=0.22, angle=10, mount="swan", elements=1, plate=0.12,
             stand_y=0.32, cls="Carbon"):
        """A rear wing: `x` is the leading edge (default: 0.42 m in from the tail), `span` a share of the car's
        width, `rise` its height above the deck under it, `angle` the trailing edge lift in degrees. Swan-neck
        stands hang it from above; pedestals hold it from below."""
        c = self.car
        L = c.L
        x = x if x is not None else L - 0.42
        hw = c.HW * span
        deck = max(self.top(x + chord * 0.5, y) or 0.0 for y in (0.0, stand_y * c.HW, hw * 0.9))
        z0 = deck + rise
        bm = bmesh.new()
        a = math.radians(angle)
        foil = self.airfoil(chord, 0.17, 0.05, a)
        self.prism(bm, [(x + px, z0 + pz) for px, pz in foil], -hw, hw, cls)
        if elements > 1:
            f2 = self.airfoil(chord * 0.5, 0.16, 0.06, a + math.radians(22))
            ox, oz = x + chord * 0.86, z0 + chord * 0.2
            self.prism(bm, [(ox + px, oz + pz) for px, pz in f2], -hw, hw, cls)
        # End plates: taller than the wing, square-cut.
        te = z0 + chord * math.sin(a)
        ep = [(x - 0.03, z0 - plate * 0.55), (x + chord + 0.04, te - plate * 0.45), (x + chord + 0.06, te + plate * 0.6),
              (x - 0.01, z0 + plate * 0.25)]
        for sd in (1, -1):
            self.prism(bm, ep, sd * hw, sd * (hw + 0.02), cls)
        # Stands.
        for sd in (1, -1):
            y = sd * stand_y * c.HW
            if mount == "swan":
                xs = x + chord * 0.95
                d = self.top(xs + 0.05, y) or deck
                pts = []
                for k in range(9):
                    t = k / 8
                    # Rises from the deck behind the wing, arcs over and hooks down onto its top surface.
                    px = xs + 0.05 - (0.05 + chord * 0.6) * (1 - math.cos(math.pi * t / 2)) ** 1.2
                    pz = d + (z0 + chord * 0.05 + 0.045 - d) * math.sin(math.pi * t / 2) ** 0.7
                    pts.append((px, pz))
                pts.append((x + chord * 0.35, z0 + 0.012))
                self._plank(bm, pts, 0.06, y, 0.025, "Satin")
            else:
                xs = x + chord * 0.3
                d = self.top(xs, y) or deck
                out = [(xs - 0.06, d - 0.02), (xs + 0.10, d - 0.02), (xs + 0.07, z0 - 0.005), (xs - 0.02, z0 - 0.005)]
                self.prism(bm, out, y - 0.014, y + 0.014, "Satin")
        return self.finish(bm, "wing")

    def _plank(self, bm, pts, width, y, thick, cls):
        """A flat plank of `width` along an (x, z) centre line, `thick` across y, centred on y."""
        left, right = [], []
        for i, (px, pz) in enumerate(pts):
            a = pts[max(0, i - 1)]
            b = pts[min(len(pts) - 1, i + 1)]
            tx, tz = b[0] - a[0], b[1] - a[1]
            ln = math.hypot(tx, tz) or 1.0
            nx, nz = -tz / ln, tx / ln
            left.append((px + nx * width / 2, pz + nz * width / 2))
            right.append((px - nx * width / 2, pz - nz * width / 2))
        out = left + list(reversed(right))
        self.prism(bm, out, y - thick / 2, y + thick / 2, cls)

    def ducktail(self, lift=0.05, reach=0.16, cls="Paint"):
        """A kicked-up lip along the boot's trailing edge, in body colour."""
        c = self.car
        bm = bmesh.new()
        rows = []
        n = 12
        for k in range(n + 1):
            y = -c.HW * 0.86 + 1.72 * c.HW * k / n
            # The boot's last edge: the furthest back point still near the top.
            zt = None
            xe = c.L - 0.02
            for i in range(40):
                xx = c.L - 0.02 - i * 0.02
                zt = self.top(xx, y)
                if zt is not None and zt > c.H * 0.55:
                    xe = xx
                    break
            if zt is None:
                zt = c.H * 0.6
            x0 = xe - reach
            z0 = self.top(x0, y) or zt
            taper = math.sin(math.pi * k / n) ** 0.25
            rows.append([(x0, y, z0 + 0.003), (xe + 0.01, y, zt + lift * taper), (xe + 0.02, y, zt + lift * taper - 0.02),
                         (xe - 0.01, y, zt - 0.02)])
        self.loft_y(bm, rows, cls)
        return self.finish(bm, "ducktail")

    def splitter(self, proud=0.06, depth=0.30, width=0.92, z=None, canards=0, cls="Carbon", lip=False):
        """A flat blade under the front bumper that follows its plan shape, sticking out `proud`. `lip` makes it
        a softer rubber lip instead (Dark, thicker, less proud). `canards` adds that many dive planes per side."""
        c = self.car
        bm = bmesh.new()
        hw = c.HW * width
        zb = z if z is not None else min((self.under(0.35, y) or 0.15) for y in (0.0, hw * 0.5)) - 0.012
        rows = []
        n = 16
        for k in range(n + 1):
            y = -hw + 2 * hw * k / n
            xf = self.nose(y, zb + 0.04)
            if xf is None:
                xf = 0.25
            th = 0.022 if lip else 0.012
            e = min(1.0, (1 - abs(2 * k / n - 1)) * 6)
            p = proud * e
            rows.append([(xf - p, y, zb), (xf + depth, y, zb), (xf + depth, y, zb + th), (xf - p + 0.01, y, zb + th)])
        self.loft_y(bm, rows, "Dark" if lip else cls)
        for sd in (1, -1):
            for j in range(canards):
                zc = zb + 0.10 + j * 0.075
                yc = sd * c.HW * 0.9
                xf = self.nose(yc * 0.97, zc) or 0.2
                out = [(xf - 0.005, zc), (xf - 0.11, zc + 0.03), (xf - 0.115, zc + 0.045), (xf + 0.05, zc + 0.015)]
                y1 = (self.side(xf + 0.06, zc) or c.HW * 0.95) + 0.02
                self.prism(bm, out, sd * (c.HW * 0.70), sd * y1, cls)
        return self.finish(bm, "splitter")

    def diffuser(self, fins=4, rise=0.16, length=0.55, cls="Carbon"):
        c = self.car
        bm = bmesh.new()
        hw = c.HW * 0.78
        x1 = c.L + 0.02
        x0 = x1 - length
        z0 = 0.10
        rows = []
        for k in range(9):
            y = -hw + 2 * hw * k / 8
            xt = self.tail(y, z0 + rise * 0.7) or c.L
            rows.append([(x0, y, z0), (xt + 0.06, y, z0 + rise), (xt + 0.06, y, z0 + rise + 0.012), (x0, y, z0 + 0.012)])
        self.loft_y(bm, rows, cls)
        for j in range(fins):
            y = -hw * 0.85 + 1.7 * hw * j / max(1, fins - 1)
            xt = self.tail(y, z0 + rise * 0.7) or c.L
            out = [(x0 + 0.08, z0 + 0.005), (xt + 0.05, z0 + rise), (xt + 0.05, z0 + 0.03), (xt - 0.08, z0 + 0.005)]
            self.prism(bm, out, y - 0.006, y + 0.006, cls)
        return self.finish(bm, "diffuser")

    def skirts(self, drop=0.03, out=0.025, cls="Carbon"):
        c = self.car
        bm = bmesh.new()
        r = c.TR + 0.06
        x0, x1 = c.FA + r, c.RA - r
        for sd in (1, -1):
            line = []
            for k in range(9):
                x = x0 + (x1 - x0) * k / 8
                zb = self.under(x, sd * c.HW * 0.7) or 0.14
                ys = self.side(x, zb + 0.06) or c.HW
                line.append((Vector((x, sd * ys, zb)), (0, sd, 0)))
            prof = [(-0.04, -drop), (out, -drop), (out, 0.012), (-0.01, 0.07)]
            self.strip(bm, line, prof, cls)
        return self.finish(bm, "skirts")

    def flares(self, flare=0.03, cls="Paint", rivets=False):
        """Arch extensions around all four wheels, standing `flare` proud of the body side."""
        c = self.car
        bm = bmesh.new()
        r = c.TR + c.d.get("arch_gap", 0.045)
        zc = c.TR + 0.01
        for x in (c.FA, c.RA):
            for sd in (1, -1):
                rows = []
                n = 18
                for k in range(n + 1):
                    a = math.radians(8 + 164 * k / n)
                    ca, sa = math.cos(a), math.sin(a)
                    ys = self.side(x + (r + 0.1) * ca, zc + (r + 0.1) * sa)
                    ys = min(ys or c.HW, c.HW * 1.01)
                    f = flare * (0.35 + 0.65 * math.sin(a) ** 0.5)
                    pts = [(r - 0.005, ys - 0.06), (r - 0.005, ys + f), (r + 0.05, ys + f * 0.8), (r + 0.11, ys - 0.01)]
                    rows.append([(x + rad * ca, sd * yy, zc + rad * sa) for rad, yy in pts])
                self.loft_y(bm, rows, cls)
                if rivets:
                    for k in range(1, 8):
                        a = math.radians(8 + 164 * k / 8)
                        ys = (self.side(x + (r + 0.1) * math.cos(a), zc + (r + 0.1) * math.sin(a)) or c.HW)
                        p = Vector((x + (r + 0.035) * math.cos(a), sd * (min(ys, c.HW * 1.01) + flare * 0.95), zc + (r + 0.035) * math.sin(a)))
                        bmesh.ops.create_cube(bm, size=0.012, matrix=__import__("mathutils").Matrix.Translation(p))
                        for f in bm.faces[-6:]:
                            f.material_index = mi("Chrome")
        return self.finish(bm, "flares")

    def bonnet(self, x0=0.18, x1=None, width=0.72, vents=0, cls="Carbon"):
        """A carbon bonnet: a skin laid over the bonnet, with heat vents if asked."""
        c = self.car
        x1 = x1 if x1 is not None else c.d["cabin"][0][0] - 0.06
        hw = c.HW * width
        bm = bmesh.new()
        nx, ny = 14, 10
        grid = []
        for i in range(nx + 1):
            x = x0 + (x1 - x0) * i / nx
            row = []
            for j in range(ny + 1):
                t = j / ny
                w = hw * (0.82 + 0.18 * math.sin(math.pi * min(1, i / nx * 2.2) / 2))
                y = -w + 2 * w * t
                z = self.top(x, y)
                row.append(bm.verts.new((x, y, (z if z is not None else c.H * 0.6) + 0.006)))
            grid.append(row)
        for a, b in zip(grid, grid[1:]):
            for j in range(ny):
                bm.faces.new([a[j], a[j + 1], b[j + 1], b[j]]).material_index = mi(cls)
        for sd in (1, -1):
            for v in range(vents):
                yc = sd * hw * (0.35 + 0.22 * v)
                xa, xb = x0 + (x1 - x0) * 0.35, x0 + (x1 - x0) * 0.75
                rows = []
                for k in range(5):
                    x = xa + (xb - xa) * k / 4
                    z = (self.top(x, yc) or c.H * 0.6) + 0.011
                    rows.append([(x, yc - 0.05, z), (x, yc + 0.05, z)])
                vs = [[bm.verts.new(p) for p in r] for r in rows]
                for a, b in zip(vs, vs[1:]):
                    bm.faces.new([a[0], a[1], b[1], b[0]]).material_index = mi("Grille")
                for k in range(1, 4):
                    x = xa + (xb - xa) * k / 4
                    z = (self.top(x, yc) or c.H * 0.6) + 0.014
                    q = [bm.verts.new(p) for p in ((x - 0.008, yc - 0.05, z), (x + 0.008, yc - 0.05, z),
                                                   (x + 0.008, yc + 0.05, z), (x - 0.008, yc + 0.05, z))]
                    bm.faces.new(q).material_index = mi("Satin")
        return self.finish(bm, "bonnet")

    def roof_spoiler(self, x=None, chord=0.30, drop=0.06, fins=True, cls="Paint"):
        """A long roof spoiler on a hatch, overhanging the rear glass, with side fins."""
        c = self.car
        cab = c.d["cabin"]
        x = x if x is not None else cab[-2][0] + 0.02
        roof = max(r[2] for r in cab if r[0] <= x + 0.05)
        hw = c.HW * cab[-2][4] * 0.98
        bm = bmesh.new()
        prof = [(x - 0.06, roof + 0.004), (x + chord, roof - drop), (x + chord + 0.01, roof - drop - 0.02),
                (x + 0.02, roof - 0.03)]
        self.prism(bm, prof, -hw, hw, cls)
        if fins:
            for sd in (1, -1):
                self.prism(bm, [(x, roof - 0.03), (x + chord + 0.02, roof - drop - 0.02), (x + chord + 0.02, roof - drop - 0.11),
                                (x + 0.04, roof - 0.12)], sd * (hw - 0.015), sd * hw, "Carbon")
        return self.finish(bm, "roof-spoiler")

    def exhaust(self, tips, depth=0.16, cls="Chrome", oval=1.0):
        """Exhaust tips: (y, z, radius) each, set into the rear bumper. `oval` stretches them sideways."""
        c = self.car
        bm = bmesh.new()
        n = 14
        for y, z, r in tips:
            xt = (self.tail(y, z) or c.L) + 0.015
            for ri, cl in ((r, cls), (r * 0.8, "Under")):
                rows = []
                for xx in (xt - depth, xt):
                    rows.append([(xx, y + ri * oval * math.cos(2 * math.pi * k / n), z + ri * math.sin(2 * math.pi * k / n))
                                 for k in range(n)])
                self.loft_y(bm, rows, cl, cap=(cl == "Under"))
            # Lip ring joining outer and inner tube at the end.
            o = [bm.verts.new((xt, y + r * oval * math.cos(2 * math.pi * k / n), z + r * math.sin(2 * math.pi * k / n))) for k in range(n)]
            i = [bm.verts.new((xt, y + r * 0.8 * oval * math.cos(2 * math.pi * k / n), z + r * 0.8 * math.sin(2 * math.pi * k / n))) for k in range(n)]
            for k in range(n):
                j = (k + 1) % n
                bm.faces.new([o[k], o[j], i[j], i[k]]).material_index = mi(cls)
        return self.finish(bm, "exhaust")

    def calipers(self, cls="Caliper", size=1.0):
        """Big brake calipers, seen through the spokes: one block on each disc, behind the axle at the front and
        ahead of it at the rear, where real calipers sit."""
        c = self.car
        bm = bmesh.new()
        rr = c.TR * 0.62
        for x, ang in ((c.FA, 150), (c.RA, 30)):
            a = math.radians(ang)
            for sd in (1, -1):
                y = sd * (c.HW * 0.86 + 0.045)
                cx, cz = x + rr * 0.72 * math.cos(a), c.TR + rr * 0.72 * math.sin(a)
                # A curved block following the disc's edge.
                outline = []
                for k in range(7):
                    t = a + math.radians(-28 + 56 * k / 6) * size
                    outline.append((x + rr * 0.92 * math.cos(t), c.TR + rr * 0.92 * math.sin(t)))
                for k in range(7):
                    t = a + math.radians(28 - 56 * k / 6) * size
                    outline.append((x + rr * 0.55 * math.cos(t), c.TR + rr * 0.55 * math.sin(t)))
                self.prism(bm, outline, y - sd * 0.03, y + sd * 0.012, cls)
        return self.finish(bm, "calipers")

    def lightroof(self, cls="Carbon"):
        """A carbon roof panel (or a carbon hardtop on a roadster), laid over the cabin's roof."""
        c = self.car
        cab = c.d["cabin"]
        x0, x1 = cab[1][0] + 0.06, cab[-2][0] - 0.04
        bm = bmesh.new()
        grid = []
        nx, ny = 12, 8
        for i in range(nx + 1):
            x = x0 + (x1 - x0) * i / nx
            roof, _ = c.roof_at(x)
            hw = c.HW * min(r[4] for r in cab) * 0.78
            row = []
            for j in range(ny + 1):
                y = -hw + 2 * hw * j / ny
                h = self.cabin_tree.ray_cast(Vector((x, y, 3.0)), Vector((0, 0, -1)))[0] if self.cabin_tree else None
                z = (h.z if h else roof) + 0.006
                row.append(bm.verts.new((x, y, z)))
            grid.append(row)
        for a, b in zip(grid, grid[1:]):
            for j in range(ny):
                bm.faces.new([a[j], a[j + 1], b[j + 1], b[j]]).material_index = mi(cls)
        return self.finish(bm, "lightroof")

    def ducts(self, x=0.55, y=0.32, length=0.34, width=0.11, cls="Grille"):
        """A pair of carbon-edged air ducts let into the panel at `x` (m back from the bumper): a tuned
        engine's cold-air intakes."""
        c = self.car
        bm = bmesh.new()
        for sd in (1, -1):
            yc = sd * c.HW * y
            for w, cl, off in ((width, "Carbon", 0.007), (width * 0.6, cls, 0.011)):
                rows = []
                for k in range(6):
                    t = k / 5
                    xx = x + length * t
                    ww = w * (0.35 + 0.65 * t)
                    zs = [(self.top(xx, yc + d) or c.H * 0.6) + off for d in (-ww / 2, ww / 2)]
                    rows.append([(xx, yc - ww / 2, zs[0]), (xx, yc + ww / 2, zs[1])])
                vs = [[bm.verts.new(p) for p in r] for r in rows]
                for a, b in zip(vs, vs[1:]):
                    bm.faces.new([a[0], a[1], b[1], b[0]]).material_index = mi(cl)
        return self.finish(bm, "ducts")

    def intercooler(self, z=(0.17, 0.31), width=0.6, at=(0.0,), fins=7):
        """A front-mount intercooler core showing in the lower front opening: a satin core with dark fins between
        end tanks, standing just proud of the bumper face. `at` gives each core's centre as a share of the
        half-width (two cores for a mid-engined car's corner intakes); `width` is each core's width as a share of
        the car's width."""
        c = self.car
        bm = bmesh.new()
        z0, z1 = z
        for a in at:
            yc = a * c.HW
            hw = c.HW * width / max(1, len(at))
            ys = [yc - hw + 2 * hw * k / 8 for k in range(9)]
            xf = min((self.nose(y, (z0 + z1) / 2) or 0.2) for y in ys) - 0.012
            # Core, then end tanks either side, then fins across the core.
            self.prism(bm, [(xf, z0), (xf + 0.05, z0), (xf + 0.05, z1), (xf, z1)], yc - hw, yc + hw, "Satin")
            for e in (yc - hw, yc + hw - 0.05):
                self.prism(bm, [(xf - 0.012, z0 - 0.015), (xf + 0.06, z0 - 0.015), (xf + 0.06, z1 + 0.015),
                                (xf - 0.012, z1 + 0.015)], e, e + 0.05, "Chrome")
            for j in range(fins):
                zz = z0 + (z1 - z0) * (j + 0.5) / fins
                self.prism(bm, [(xf - 0.006, zz - 0.006), (xf + 0.01, zz - 0.006), (xf + 0.01, zz + 0.006),
                                (xf - 0.006, zz + 0.006)], yc - hw + 0.05, yc + hw - 0.05, "Grille")
        return self.finish(bm, "intercooler")

    def box(self, boxes):
        """Stock pieces kept as boxes in cars.py (a stock wing, a stock lip)."""
        bm = bmesh.new()
        for (x0, x1), (y0, y1), (z0, z1), cls in boxes:
            out = [(x0, z0), (x1, z0), (x1, z1), (x0, z1)]
            self.prism(bm, out, y0, y1, cls)
        return self.finish(bm, "box")


BUILDERS = {
    "wing": Kit.wing, "ducktail": Kit.ducktail, "splitter": Kit.splitter, "diffuser": Kit.diffuser,
    "skirts": Kit.skirts, "flares": Kit.flares, "bonnet": Kit.bonnet, "roof_spoiler": Kit.roof_spoiler,
    "exhaust": Kit.exhaust, "box": Kit.box, "calipers": Kit.calipers, "ducts": Kit.ducts, "intercooler": Kit.intercooler, "lightroof": Kit.lightroof,
}


def build_piece(kit, spec):
    kind, opts = spec
    ob = BUILDERS[kind](kit, **opts)
    for cname in CLASSES:
        if cname not in [m.name for m in ob.data.materials]:
            ob.data.materials.append(bpy.data.materials[cname])
    return ob
