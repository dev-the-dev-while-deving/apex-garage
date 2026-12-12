"""Write the per-car upgrade files (upgrades/<vehicle id>/*.json) and the list the game compiles in.

Run: python3 tools/upgrades.py

Each upgrade changes the car's own values by amounts worked out here, with the working written into each
value's `est` note, and names the kit pieces (tools/blender/cars.py `kit=`) that show it on the car. All values
are estimates for typical parts of each kind; none is a published figure for a named product.
"""
import json
import os
import shutil

ROOT = os.path.join(os.path.dirname(__file__), "..")
RHO = 1.225
V160 = 160 / 3.6


def cars():
    out = {}
    for f in os.listdir(os.path.join(ROOT, "vehicles")):
        v = json.load(open(os.path.join(ROOT, "vehicles", f)))
        comps = {}
        for c in v["components"]:
            slot = c["type"] + ("." + c["axle"] if c["type"] in ("tyre", "suspension", "brakes") else "")
            comps[slot] = c
        out[v["id"]] = comps
    return out


CARS = cars()


def val(car, slot, field):
    return CARS[car][slot][field]["v"]


def ch(slot, field, est, add=None, scale=None, set=None, front_share=None, shape=None):
    c = dict(slot=slot, field=field)
    if shape is not None:
        c["shape"] = shape
    for k, v in (("add", add), ("scale", scale), ("set", set), ("front_share", front_share)):
        if v is not None:
            c[k] = round(v, 6)
    c["est"] = est
    return c


def kg_at_160(cla):
    return 0.5 * RHO * V160 ** 2 * abs(cla) / 9.81


def mass(car, kg, why, where):
    """A mass change at `where` m behind the front axle (negative: ahead of it)."""
    wb = val(car, "body", "wheelbase_m")
    share = (wb - where) / wb
    return ch("body", "mass_kg", f"{why} Its weight sits {where:.2f} m behind the front axle, so "
              f"{share * 100:.0f}% of the change lands on the front wheels.", add=kg, front_share=share)


def rebalance(car, what, cla):
    """Rear downforce alone makes a car push wide in fast corners: a tuner fitting a wing softens the front bar
    a step to keep the balance."""
    k = max(0.7, 1 - abs(cla) * 0.6)
    return [ch("suspension.front", "anti_roll_bar_n_per_m", f"{what}: set-up to suit it, front bar softened to "
               f"x{k:.2f} so the extra rear grip doesn't turn into understeer.", scale=k)]


def downforce(car, axle, cla, dcd, what, kg, where):
    a = "front" if axle == "front" else "rear"
    out = [ch("aero", f"lift_area_{a}_m2",
              f"{what}: lift coefficient x area of {cla:+.2f} m2 (negative is downforce), about "
              f"{kg_at_160(cla):.0f} kg of {a} downforce at 160 km/h from 1/2 x 1.225 x 44.4^2 x {abs(cla):.2f}.",
              add=cla)]
    if dcd:
        out.append(ch("aero", "drag_coefficient",
                      f"{what}: {dcd:+.3f} on the drag coefficient, typical of the drag a device this size adds for "
                      f"its downforce (lift-to-drag around {abs(cla) / max(1e-6, abs(dcd) * val(car, 'aero', 'frontal_area_m2')):.0f}).",
                      add=dcd))
    if kg:
        out.append(mass(car, kg, f"{what}: {kg:+.1f} kg for the part and its mounts.", where))
    if axle == "rear" and abs(cla) >= 0.05:
        out += rebalance(car, what, cla)
    return out


def tyre_size(car, axle, rim, width):
    """Keep the tyre's overall diameter on a new rim: the sidewall makes up the difference."""
    w0, a0, r0 = (val(car, f"tyre.{axle}", k) for k in ("width_mm", "aspect_pct", "rim_in"))
    d = r0 * 25.4 + 2 * w0 * a0 / 100
    a = round((d - rim * 25.4) / 2 / width * 100 / 5) * 5
    return a, d


def wheels(car, name, rim_in, widths, per_wheel_kg, inertia, rim_name, why):
    out = []
    for axle, w in zip(("front", "rear"), widths):
        a, d = tyre_size(car, axle, rim_in, w)
        r0 = val(car, f"tyre.{axle}", "rim_in")
        if rim_in != r0:
            out.append(ch(f"tyre.{axle}", "rim_in", f"{name}: {rim_in}-inch rims.", set=rim_in))
            out.append(ch(f"tyre.{axle}", "aspect_pct",
                          f"{name}: profile chosen to keep the tyre's {d:.0f} mm overall diameter on the new rim.",
                          set=a))
        if w != val(car, f"tyre.{axle}", "width_mm"):
            out += widen(car, axle, w, name)
        out.append(ch(f"tyre.{axle}", "wheel_inertia_kgm2",
                      f"{name}: {why} Wheel and tyre inertia scales with the mass at the rim, {inertia:.2f} of stock.",
                      scale=inertia))
    wb = val(car, "body", "wheelbase_m")
    out.append(ch("body", "mass_kg", f"{name}: {per_wheel_kg:+.1f} kg per wheel, four wheels, split evenly "
                  f"between the axles.", add=4 * per_wheel_kg, front_share=0.5))
    return out


def widen(car, axle, w, name):
    """A wider tyre: the same load spreads over a wider contact patch, so the load at which grip starts to fall
    away rises with the width."""
    w0 = val(car, f"tyre.{axle}", "width_mm")
    return [
        ch(f"tyre.{axle}", "width_mm", f"{name}: {w} mm tyres.", set=w),
        ch(f"tyre.{axle}", "nominal_load_n", f"{name}: a {w} mm tread spreads each newton over {w / w0:.2f} times "
           f"the {w0:.0f} mm tread's width, so the load where grip per newton starts to fall rises by that ratio.",
           scale=w / w0),
    ]


def alignment(car, name):
    """A track alignment with the coilovers: more negative camber, so the outside tyres stand flatter when the
    body rolls."""
    out = []
    for axle, d in (("front", -0.9), ("rear", -0.5)):
        if CARS[car][f"suspension.{axle}"].get("static_camber_deg"):
            out.append(ch(f"suspension.{axle}", "static_camber_deg", f"{name}: track alignment, {d:+.1f} degrees of "
                          "camber, a usual track-day setting.", add=d))
    if driven(car) == "front":
        out.append(ch("suspension.rear", "anti_roll_bar_n_per_m", f"{name}: a much stiffer rear bar, as front-drive "
                      "track cars run, so the car rotates instead of pushing wide.", scale=1.8))
    return out


def driven(car):
    return CARS[car]["differential"]["driven_axle"]


def lowering(car, name, mm, spring, damper, bar):
    k = mm / 1000
    out = [
        ch("body", "cg_height_m", f"{name}: the sprung mass, about 85% of the car, drops {abs(mm)} mm, so the "
           f"centre of gravity drops about {abs(mm) * 0.85:.0f} mm.", add=k * 0.85),
        ch("aero", "lift_area_front_m2", f"{name}: a lower nose seals the underbody a little: about -0.02 m2.",
           add=-0.02),
    ]
    for axle in ("front", "rear"):
        s = f"suspension.{axle}"
        out.append(ch(s, "spring_rate_n_per_m", f"{name}: springs {spring:.2f} times stock, as typical for a "
                      f"{abs(mm)} mm drop that must not bottom out.", scale=spring))
        out.append(ch(s, "travel_m", f"{name}: lowering by {abs(mm)} mm takes about that much off the bump travel.",
                      add=k))
        if damper != 1:
            for f in ("damper_bump_ns_per_m", "damper_rebound_ns_per_m"):
                out.append(ch(s, f, f"{name}: damping scaled with the square root of the spring rate to keep the "
                              f"damping ratio, x{damper:.2f}.", scale=damper))
        b = bar
        if bar != 1 and driven(car) == "front":
            # Front-drive cars are tuned with a much stiffer rear bar and the front left alone, so the car
            # rotates instead of pushing wide.
            b = 1.0 if axle == "front" else bar * 1.5
        if b != 1:
            out.append(ch(s, "anti_roll_bar_n_per_m", f"{name}: stiffer adjustable bar, x{b:.2f}"
                          + (", the rear set stiffest as is usual on front-drive cars." if driven(car) == "front" else "."),
                          scale=b))
        rc = CARS[car][s].get("roll_centre_height_m")
        if rc:
            out.append(ch(s, "roll_centre_height_m", f"{name}: on these linkages the roll centre drops by about as "
                          f"much as the body.", add=k))
    return out


def exhaust(car, name, kg_saved, torque, loud, muffling, crackle, header="equal_length"):
    stock = CARS[car]["exhaust"]
    snd = dict(stock["sound"])
    snd.update(loudness=round(snd["loudness"] * loud, 2), muffling=muffling, crackle=crackle,
               est=f"{name}: tuned by ear from the stock note: louder by x{loud:.2f}, less muffled, more overrun "
                   "crackle, as recordings of sport systems on this kind of engine sound.")
    return dict(
        type="exhaust",
        header=dict(v=header, est="Defines the part."),
        mass_kg=dict(v=round(stock["mass_kg"]["v"] - kg_saved, 1),
                     est=f"{name}: thin-wall titanium or stainless saves about {kg_saved} kg over the stock system."),
        torque_scale=dict(v=torque, est=f"{name}: freer flow, typically a {(torque - 1) * 100:.0f}% gain on a "
                          "naturally aspirated engine."),
        sound=snd,
    )


def U(car, uid, name, category, group, desc, changes=(), pieces=(), rim=None, ride=0, track=0, component=None,
      tyre=None):
    u = dict(format="apex-upgrade/0.1", id=uid, name=name, description=desc + " Values are estimates.",
             category=category, group=group, fits=[car], changes=list(changes))
    if component:
        u["component"] = component
    look = {}
    if pieces:
        look["pieces"] = list(pieces)
    if rim:
        look["rim"] = rim
    if tyre:
        look["tyre"] = tyre
    if ride:
        look["ride_mm"] = ride
    if track:
        look["track_mm"] = track
    u["look"] = look
    u["sources"] = []
    return u


def common(car, short, rims, bonnet_kg=None, bonnet_piece="bonnet-carbon", lower=True):
    """Suspension, wheels, skirts, diffuser and bonnet, the upgrades every road car gets (sized for each car)."""
    wb = val(car, "body", "wheelbase_m")
    out = []
    if lower:
        out.append(U(car, f"{short}-springs", "Lowering springs", "suspension", "suspension",
                     "Shorter, stiffer springs on the stock dampers: the body sits 25 mm lower and rolls less.",
                     lowering(car, "Lowering springs", -25, 1.25, 1.0, 1.0), ride=-25))
        out.append(U(car, f"{short}-coilovers", "Track coilovers", "suspension", "suspension",
                     "Height-adjustable coilovers set 35 mm down, with stiffer springs, matched dampers and a "
                     "stiffer bar for track days.",
                     lowering(car, "Track coilovers", -35, 1.6 if driven(car) == "front" else 1.3,
                              1.26 if driven(car) == "front" else 1.14, 1.0) + alignment(car, "Track coilovers"),
                     ride=-35))
    for r in rims:
        out.append(U(car, f"{short}-{r['id']}", r["name"], "wheels", "wheels", r["desc"],
                     wheels(car, r["name"], r["rim_in"], r["widths"], r["kg"], r["inertia"], r["rim"], r["why"]),
                     rim=r["rim"], track=r.get("track", 0)))
    out += extras(car, short)
    out.append(U(car, f"{short}-skirts", "Side skirts", "aero", "skirts",
                 "Carbon side skirts that stop air spilling under the sills.",
                 downforce(car, "front", -0.02, 0, "Side skirts", 0, 0)
                 + downforce(car, "rear", -0.02, 0, "Side skirts", 2.5, wb / 2), pieces=["skirts"]))
    out.append(U(car, f"{short}-diffuser", "Rear diffuser", "aero", "diffuser",
                 "A carbon diffuser with vertical strakes: it speeds the air out from under the car.",
                 downforce(car, "rear", -0.08, -0.003, "Rear diffuser", 3, wb + 0.7), pieces=["diffuser"]))
    if bonnet_kg:
        vents = "vented" in bonnet_piece
        out.append(U(car, f"{short}-bonnet", "Vented carbon bonnet" if vents else "Carbon bonnet", "body", "bonnet",
                     "A carbon-fibre bonnet" + (" with heat-extraction vents" if vents else "") + ", lighter than "
                     "the stock panel.",
                     [mass(car, -bonnet_kg, f"Carbon bonnet: {bonnet_kg} kg lighter than the stock panel, typical "
                           "of carbon replacements.", -0.3)]
                     + (downforce(car, "front", -0.02, 0, "Bonnet vents", 0, 0) if vents else []),
                     pieces=[bonnet_piece]))
    return out


TUNE = {  # torque gain, and why
    "mazda-mx5-nd2-sport-6mt": (1.06, "a cold-air intake, 4-2-1 header and remap on a 2.0 naturally aspirated four "
                                "typically gain 5-8%"),
    "hot-hatch-gti-mk8": (1.18, "a stage-1 remap of a 2.0 turbo four raises boost: 15-20% more torque is typical"),
    "rotary-rx8": (1.05, "an intake and remap on the naturally aspirated rotary gain about 5%"),
    "flat6-cayman-gt4": (1.05, "an intake and remap on a 4.0 naturally aspirated flat six gain about 5%"),
    "v8-gt-amg-gt": (1.15, "a remap of a twin-turbo V8 raises boost: 12-18% more torque is typical"),
    "v10-supercar-lfa": (1.04, "an intake and remap on a highly tuned naturally aspirated V10 gain only 3-5%"),
}
# Turbo kits: torque factor by rpm over the car's own curve, boost share and spool time, then kilograms at the
# engine (turbo, manifold, oil and water lines; m behind the front axle) and in the nose (intercooler and pipes).
TURBO = {
    "mazda-mx5-nd2-sport-6mt": ("Turbo kit", [[1500, 1.0], [2500, 1.12], [3500, 1.38], [4500, 1.48], [6500, 1.45],
                                              [7500, 1.38]], 0.31, 0.45, 12, 0.3, 8,
                                "a bolt-on turbo kit at about 0.5 bar on the 2.0 four: kits of this kind make "
                                "roughly 40-50% more torque once on boost, little below 2500 rpm"),
    "hot-hatch-gti-mk8": ("Hybrid turbo", [[1600, 0.92], [2500, 1.15], [3500, 1.42], [5000, 1.5], [6000, 1.55],
                                           [6800, 1.5]], 0.35, 0.4, 4, -0.2, 6,
                          "a larger hybrid turbo, bigger intercooler and stage-2 map: about 50% more torque from "
                          "3500 rpm, a touch less low down where the bigger turbine is slower to spool"),
    "rotary-rx8": ("Turbo kit", [[2500, 1.0], [3500, 1.2], [4500, 1.42], [7000, 1.45], [8200, 1.4],
                                 [9000, 1.3]], 0.31, 0.5, 14, 0.2, 8,
                   "a single-turbo kit on the RENESIS rotary at modest boost: about 40-45% more torque on boost"),
    "flat6-cayman-gt4": ("Twin-turbo kit", [[2000, 1.0], [3000, 1.15], [4000, 1.35], [6800, 1.38], [8000, 1.3]],
                         0.28, 0.45, 25, 2.1, 8,
                         "a twin-turbo conversion of the 4.0 flat six at low boost: about 35% more torque from "
                         "4000 rpm, the naturally aspirated pull kept below 2500"),
    "v8-gt-amg-gt": ("Big turbos", [[1600, 0.95], [2500, 1.12], [3500, 1.3], [6000, 1.38], [7000, 1.35]],
                     0.3, 0.45, 6, 0.4, 4,
                     "larger turbos, intercoolers and a map on the twin-turbo V8: about 35% more torque from "
                     "3500 rpm, slower to come in than the stock turbos"),
    "v10-supercar-lfa": ("Twin-turbo kit", [[3000, 1.0], [4000, 1.15], [5000, 1.32], [7600, 1.38], [9000, 1.3]],
                         0.28, 0.4, 22, 0.4, 8,
                         "a twin-turbo conversion of the V10 at low boost: about 35% more torque above 5000 rpm"),
}
WEIGHT = {"mazda-mx5-nd2-sport-6mt": 22, "hot-hatch-gti-mk8": 45, "rotary-rx8": 40, "flat6-cayman-gt4": 30,
          "v8-gt-amg-gt": 40, "v10-supercar-lfa": 20}


def extras(car, short):
    """Tyres, engine tune, brakes and weight: the upgrades a driver feels most."""
    out = []
    mu = val(car, "tyre.front", "peak_mu")
    tyres = ([("sport", "Sport tyres", 1.06, 0.95, 1.0, "sport", "Ultra-high-performance road tyres."),
              ("semi", "Semi-slick tyres", 1.14, 0.9, 1.1, "semi", "Road-legal track tyres with a shallow tread."),
              ("slick", "Track slicks", 1.3, 0.85, 1.15, "slick", "Racing slicks: far more grip, dry track only.")]
             if mu < 1.05 else
             [("semi", "Track semi-slicks", 1.07, 0.92, 1.08, "semi", "A stickier, track-focused compound than the "
               "car's already sporty tyres."),
              ("slick", "Track slicks", 1.18, 0.85, 1.15, "slick", "Racing slicks: far more grip, dry track only.")])
    for tid, name, k, ls, rr, mark, desc in tyres:
        changes = []
        for axle in ("front", "rear"):
            t = f"tyre.{axle}"
            changes += [
                ch(t, "peak_mu", f"{name}: peak grip x{k:.2f} the car's own tyres, as skidpad tests of this kind of "
                   f"compound against {'road' if mu < 1.05 else 'sports'} tyres show.", scale=k),
                ch(t, "load_sensitivity", f"{name}: a stiffer carcass loses less grip under load, x{ls:.2f}.",
                   scale=ls),
                ch(t, "rolling_resistance", f"{name}: a softer compound rolls with more loss, x{rr:.2f}.",
                   scale=rr),
            ]
            if CARS[car][t].get("peak_mu_long"):
                changes.append(ch(t, "peak_mu_long", f"{name}: braking and traction grip rise with cornering "
                                  f"grip, x{k:.2f}.", scale=k))
        out.append(U(car, f"{short}-tyres-{tid}", name, "tyres", "tyres", desc, changes, tyre=mark))
    k, why = TUNE[car]
    out.append(U(car, f"{short}-tune", "Intake and engine tune", "engine", "engine",
                 "Cold-air intakes and a remap: more pull everywhere in the rev range.",
                 [ch("engine", "torque_curve", f"Intake and tune: torque x{k:.2f} at every rpm; {why}.", scale=k)],
                 pieces=["intake-ducts"]))
    name, shape, share, spool, kg_eng, at_eng, kg_nose, why = TURBO[car]
    out.append(U(car, f"{short}-turbo", name, "engine", "engine",
                 "Forced induction with a front-mount intercooler: far more power once on boost, with a moment of "
                 "lag as the turbo spools up. Replaces the intake tune.",
                 [ch("engine", "torque_curve", f"{name}: {why}. Torque rises by rpm as the shape gives.",
                     shape=shape),
                  ch("engine", "boost_share", f"{name}: off boost the engine makes about its own torque, so "
                     f"{share * 100:.0f}% of the boosted torque waits for the turbo.", set=share),
                  ch("engine", "spool_s", f"{name}: a turbo of this size builds boost in about {spool:.2f} s "
                     "at peak-torque revs, longer lower down.", set=spool),
                  mass(car, kg_eng, f"{name}: {kg_eng} kg of turbo, manifold and lines at the engine.", at_eng),
                  mass(car, kg_nose, f"{name}: {kg_nose} kg of intercooler and pipes in the nose.", -0.6)],
                 pieces=["intercooler", "intake-ducts"]))
    out.append(U(car, f"{short}-brakes", "Big brake kit", "brakes", "brakes",
                 "Bigger two-piece discs and six-piston calipers in yellow: more stopping power and less fade.",
                 [ch("brakes.front", "max_torque_nm", "Big brakes: bigger discs and pistons, about 30% more torque.",
                     scale=1.3),
                  ch("brakes.front", "disc_diameter_mm", "Big brakes: 30 mm larger discs.", add=30),
                  ch("brakes.rear", "max_torque_nm", "Big brakes: rear uprated about 20% to keep the balance.",
                     scale=1.2),
                  ch("body", "mass_kg", "Big brakes: two-piece discs save about 0.5 kg a corner despite their size.",
                     add=-2, front_share=0.5)],
                 pieces=["brakes-big"]))
    kg = WEIGHT[car]
    out.append(U(car, f"{short}-weight", "Lightweight pack", "body", "weight",
                 "Carbon roof, light seats, a lithium battery and less sound deadening.",
                 [mass(car, -kg, f"Lightweight pack: {kg} kg out, typical for a carbon roof, bucket seats, a "
                       "lithium battery and stripped deadening on this kind of car.", val(car, "body", "wheelbase_m") * 0.5),
                  ch("body", "cg_height_m", "Lightweight pack: weight taken mostly from up high (roof, seats).",
                     add=-0.004)],
                 pieces=["lightroof"]))
    return out


def flares(car, short, width_front, width_rear, mm, piece="flares", rivets=False):
    name = "Riveted over-fenders" if rivets else "Wide arches"
    changes = [
        ch("body", "track_front_m", f"{name}: wheels spaced out {mm} mm each side to fill them.", add=2 * mm / 1000),
        ch("body", "track_rear_m", f"{name}: wheels spaced out {mm} mm each side to fill them.", add=2 * mm / 1000),
        ch("aero", "frontal_area_m2", f"{name}: {2 * mm} mm of extra width over the wheels, about 0.35 m tall.",
           add=2 * mm / 1000 * 0.35),
        ch("aero", "drag_coefficient", f"{name}: wider, more exposed wheels add a little drag.", add=0.008),
        *widen(car, "front", width_front, name),
        *widen(car, "rear", width_rear, name),
        mass(car, 6, f"{name}: {6} kg for the panels and the wider tyres.", val(car, "body", "wheelbase_m") / 2),
    ]
    return U(car, f"{short}-{piece}", name, "body", "arches",
             f"{name} {mm} mm a side, with wider tyres underneath: a wider track and more rubber on the road.",
             changes, pieces=[piece], track=mm)


def build():
    ups = []
    mx5 = "mazda-mx5-nd2-sport-6mt"
    ups += [
        U(mx5, "mx5-lip", "Front lip", "aero", "splitter", "A flexible rubber lip under the front bumper.",
          downforce(mx5, "front", -0.04, 0.003, "Front lip", 1.5, -0.7), pieces=["splitter-lip"]),
        U(mx5, "mx5-ducktail", "Ducktail boot lip", "aero", "wing", "A body-coloured kick on the boot lid's "
          "trailing edge.", downforce(mx5, "rear", -0.06, 0.0, "Ducktail", 1.0, 3.0), pieces=["ducktail"]),
        U(mx5, "mx5-wing", "Swan-neck GT wing", "aero", "wing", "A single-element carbon wing hung from swan-neck "
          "stands, for real rear downforce on track.",
          downforce(mx5, "rear", -0.32, 0.035, "GT wing", 6.0, 2.95), pieces=["wing-gt"]),
        flares(mx5, "mx5", 225, 225, 35, rivets=True),
        U(mx5, "mx5-exhaust", "Centre-exit titanium", "exhaust", "exhaust", "Twin titanium tips in the middle of "
          "the bumper, a harder, rasping four-cylinder note.",
          component=exhaust(mx5, "Centre-exit titanium", 7, 1.02, 1.5, 0.4, 0.3), pieces=["exhaust-centre"]),
    ]
    ups += common(mx5, "mx5", [
        dict(id="forged", name="17-inch forged six-spoke", rim_in=17, widths=(205, 205), kg=-1.0, inertia=0.92,
             rim="forged6-bronze", desc="Bronze forged six-spokes, an inch bigger with lower-profile tyres.",
             why="Forged rims are about 1 kg lighter a corner than the stock cast 16s, despite the extra inch."),
        dict(id="track-wheel", name="15-inch track wheel", rim_in=15, widths=(205, 205), kg=-2.2, inertia=0.82,
             rim="mesh-white", desc="Small, very light white mesh wheels for track days, on taller tyres.",
             why="A 15-inch lightweight rim saves about 2.2 kg a corner."),
    ], bonnet_kg=4, bonnet_piece="bonnet-carbon")

    gti = "hot-hatch-gti-mk8"
    ups += [
        U(gti, "gti-splitter", "Splitter with canards", "aero", "splitter", "A carbon splitter with one dive "
          "plane a side.", downforce(gti, "front", -0.14, 0.012, "Splitter and canards", 3.0, -0.75),
          pieces=["splitter-cs"]),
        U(gti, "gti-roof", "Long roof spoiler", "aero", "roof", "A longer roof spoiler with carbon side fins, as on "
          "track-focused hatches.", downforce(gti, "rear", -0.12, 0.006, "Roof spoiler", 1.5, 3.3),
          pieces=["roof-cs"]),
        U(gti, "gti-exhaust", "Titanium quad", "exhaust", "exhaust", "Four bigger titanium tips and a freer "
          "system with more overrun crackle.",
          component=exhaust(gti, "Titanium quad", 8, 1.02, 1.5, 0.45, 0.4), pieces=["exhaust-ti"]),
    ]
    ups += common(gti, "gti", [
        dict(id="forged", name="19-inch forged twin-spoke", rim_in=19, widths=(235, 235), kg=-1.5, inertia=0.95,
             rim="twin5-black", desc="Black forged twin-spokes with 235 tyres.",
             why="Forged 19s weigh about 1.5 kg less a corner than the cast 18s."),
        dict(id="track-wheel", name="18-inch track wheel", rim_in=18, widths=(235, 235), kg=-2.5, inertia=0.85,
             rim="forged6-bronze", desc="Light bronze six-spokes with wider track tyres.",
             why="Flow-formed 18s save about 2.5 kg a corner."),
    ], bonnet_kg=9, bonnet_piece="bonnet-carbon")

    rx8 = "rotary-rx8"
    ups += [
        U(rx8, "rx8-lip", "Front lip", "aero", "splitter", "A flexible rubber lip under the front bumper.",
          downforce(rx8, "front", -0.04, 0.003, "Front lip", 1.5, -0.8), pieces=["splitter-lip"]),
        U(rx8, "rx8-wing", "Boot-lid wing", "aero", "wing", "A pedestal wing on the boot lid.",
          downforce(rx8, "rear", -0.22, 0.022, "Boot-lid wing", 4.0, 3.3), pieces=["wing-r"]),
        flares(rx8, "rx8", 245, 245, 30),
        U(rx8, "rx8-exhaust", "Twin oval", "exhaust", "exhaust", "Large oval tips and a free-flowing system: the "
          "rotary's buzz becomes a howl.",
          component=exhaust(rx8, "Twin oval", 7, 1.03, 1.4, 0.35, 0.5), pieces=["exhaust-oval"]),
    ]
    ups += common(rx8, "rx8", [
        dict(id="forged", name="18-inch forged six-spoke", rim_in=18, widths=(225, 225), kg=-1.8, inertia=0.9,
             rim="forged6-gunmetal", desc="Gunmetal forged six-spokes.",
             why="Forged 18s save about 1.8 kg a corner over the stock cast wheels."),
        dict(id="track-wheel", name="17-inch track wheel", rim_in=17, widths=(235, 235), kg=-2.4, inertia=0.84,
             rim="mesh-white", desc="Light white mesh wheels with wider, taller track tyres.",
             why="Lightweight 17s save about 2.4 kg a corner."),
    ], bonnet_kg=4, bonnet_piece="bonnet-vented")

    gt4 = "flat6-cayman-gt4"
    ups += [
        U(gt4, "gt4-wing", "Clubsport twin-element wing", "aero", "wing", "A taller, two-element swan-neck wing "
          "in place of the stock fixed wing.",
          downforce(gt4, "rear", -0.42, 0.03, "Clubsport wing", 3.0, 3.0), pieces=["wing-cs"]),
        U(gt4, "gt4-splitter", "Splitter with dive planes", "aero", "splitter", "A deeper splitter extension and "
          "two dive planes a side, to balance the bigger wing.",
          downforce(gt4, "front", -0.16, 0.014, "Splitter and dive planes", 2.5, -0.9), pieces=["splitter-cs"]),
        U(gt4, "gt4-exhaust", "Titanium centre twin", "exhaust", "exhaust", "Two big titanium tips in the middle, "
          "and a sharper flat-six howl.",
          component=exhaust(gt4, "Titanium centre twin", 9, 1.02, 1.35, 0.4, 0.35), pieces=["exhaust-ti"]),
    ]
    ups += common(gt4, "gt4", [
        dict(id="centrelock", name="20-inch centre-lock forged", rim_in=20, widths=(245, 295), kg=-1.7,
             inertia=0.9, rim="centrelock10", desc="Forged ten-spokes with a single centre-lock nut.",
             why="Forged centre-lock rims are about 1.7 kg lighter a corner."),
    ], bonnet_kg=3, bonnet_piece="bonnet-vented")

    amg = "v8-gt-amg-gt"
    ups += [
        U(amg, "amg-wing", "Two-tier pedestal wing", "aero", "wing", "A two-element wing on pedestals, in place of "
          "the stock pop-up spoiler.",
          downforce(amg, "rear", -0.5, 0.04, "Two-tier wing", 5.0, 3.4), pieces=["wing-twin"]),
        U(amg, "amg-splitter", "Splitter with canards", "aero", "splitter", "A carbon splitter with one canard a "
          "side.", downforce(amg, "front", -0.16, 0.012, "Splitter and canards", 3.0, -0.8),
          pieces=["splitter-cs"]),
        flares(amg, "amg", 275, 305, 30),
        U(amg, "amg-exhaust", "Titanium centre exit", "exhaust", "exhaust", "Twin titanium tips in the middle "
          "and a louder cross-plane rumble.",
          component=exhaust(amg, "Titanium centre exit", 12, 1.02, 1.35, 0.35, 0.6, header="unequal_length"),
          pieces=["exhaust-ti"]),
    ]
    ups += common(amg, "amg", [
        dict(id="forged", name="20-inch forged ten-spoke", rim_in=20, widths=(265, 305), kg=-1.5, inertia=0.93,
             rim="forged10-black", desc="Black forged ten-spokes, an inch bigger.",
             why="Forged 20s weigh about 1.5 kg less a corner than the cast 19s."),
    ], bonnet_kg=6, bonnet_piece="bonnet-vented")

    lfa = "v10-supercar-lfa"
    ups += [
        U(lfa, "lfa-wing", "Ring-package fixed wing", "aero", "wing", "A bigger fixed wing on pedestals in place "
          "of the stock active wing.",
          downforce(lfa, "rear", -0.32, 0.022, "Fixed wing", 2.0, 3.3), pieces=["wing-ring"]),
        U(lfa, "lfa-splitter", "Ring-package splitter", "aero", "splitter", "A deeper splitter with canards.",
          downforce(lfa, "front", -0.14, 0.012, "Splitter and canards", 2.0, -0.85), pieces=["splitter-ring"]),
        U(lfa, "lfa-exhaust", "Titanium triple", "exhaust", "exhaust", "Bigger titanium triple tips, and an even "
          "harder wail.",
          component=exhaust(lfa, "Titanium triple", 4, 1.01, 1.25, 0.3, 0.2), pieces=["exhaust-ti"]),
    ]
    ups += common(lfa, "lfa", [
        dict(id="forged", name="20-inch forged ten-spoke", rim_in=20, widths=(265, 305), kg=-1.2, inertia=0.93,
             rim="forged10", desc="Lighter forged ten-spokes in silver.",
             why="Lighter forged rims save about 1.2 kg a corner."),
    ])
    return ups


def f1_setup():
    """The F1 car's setup sheet for the garages (Night Run v3): two choices in each of six groups, each a change
    from the car's own (medium) setting. The working for every number is in its `est` note."""
    f1 = "f1-2025"
    v250 = 250 / 3.6

    def kg250(cla):
        return 0.5 * RHO * v250 ** 2 * abs(cla) / 9.81

    cla = val(f1, "aero", "lift_area_front_m2") + val(f1, "aero", "lift_area_rear_m2")
    cd = val(f1, "aero", "drag_coefficient")

    def wings(uid, name, k_lift, k_drag, desc, why):
        return U(f1, uid, name, "aero", "wing", desc, [
            ch("aero", "lift_area_front_m2", f"{why} Front wing downforce x{k_lift}.", scale=k_lift),
            ch("aero", "lift_area_rear_m2", f"{why} Rear wing downforce x{k_lift}; the car's own wings make about "
               f"{kg250(cla):.0f} kg of downforce at 250 km/h, these about {kg250(cla * k_lift):.0f} kg.",
               scale=k_lift),
            ch("aero", "drag_coefficient", f"{why} Drag coefficient x{k_drag} ({cd} to {cd * k_drag:.2f}): "
               "wing angle trades downforce for drag at roughly this ratio on a modern F1 car.", scale=k_drag),
        ])

    fd = val(f1, "differential", "final_drive")

    def gears(uid, name, k, desc):
        return U(f1, uid, name, "gearing", "gearing", desc, [
            ch("differential", "final_drive", f"Final drive x{k} ({fd} to {fd * k:.2f}): every gear is "
               f"{abs(k - 1) * 100:.0f}% {'shorter' if k > 1 else 'longer'}, so top speed at the limiter moves "
               f"about {abs(1 / k - 1) * 100:.0f}% the other way.", scale=k),
        ])

    bf = val(f1, "brakes.front", "max_torque_nm")
    br = val(f1, "brakes.rear", "max_torque_nm")

    def bias(uid, name, kf, kr, desc):
        was = bf / (bf + br) * 100
        now = bf * kf / (bf * kf + br * kr) * 100
        why = f"Brake bias from {was:.0f}% to {now:.0f}% front (share of brake torque)."
        return U(f1, uid, name, "brakes", "brake-bias", desc, [
            ch("brakes.front", "max_torque_nm", f"{why} Front brake torque x{kf}.", scale=kf),
            ch("brakes.rear", "max_torque_nm", f"{why} Rear brake torque x{kr}.", scale=kr),
        ])

    def springs(uid, name, ks, kb, kd, desc, why):
        out = []
        for axle in ("front", "rear"):
            slot = "suspension." + axle
            out += [
                ch(slot, "spring_rate_n_per_m", f"{why} Springs x{ks}.", scale=ks),
                ch(slot, "anti_roll_bar_n_per_m", f"{why} Anti-roll bar x{kb}.", scale=kb),
                ch(slot, "damper_bump_ns_per_m", f"{why} Dampers x{kd} to match the springs.", scale=kd),
                ch(slot, "damper_rebound_ns_per_m", f"{why} Dampers x{kd} to match the springs.", scale=kd),
            ]
        return U(f1, uid, name, "suspension", "springs", desc, out)

    lock = val(f1, "differential", "locking")

    def diff(uid, name, to, desc, why):
        return U(f1, uid, name, "diff", "diff", desc, [
            ch("differential", "locking", f"{why} Locking from {lock} to {to}.", set=to),
        ])

    def compound(uid, name, kmu, krr, desc, why):
        out = []
        for axle in ("front", "rear"):
            slot = "tyre." + axle
            out += [
                ch(slot, "peak_mu", f"{why} Peak grip x{kmu}.", scale=kmu),
                ch(slot, "peak_mu_long", f"{why} Braking and traction grip x{kmu}.", scale=kmu),
                ch(slot, "rolling_resistance", f"{why} Rolling loss x{krr}.", scale=krr),
            ]
        return U(f1, uid, name, "tyres", "tyres", desc, out)

    return [
        wings("f1-wing-low", "Low-downforce wings", 0.75, 0.85,
              "Flatter wings for fast roads: faster on the straights, less grip in quick corners.",
              "Low-downforce wings, as run at the fastest circuits: about a quarter less downforce."),
        wings("f1-wing-high", "High-downforce wings", 1.2, 1.12,
              "Steeper wings for twisty roads: more grip in fast corners, slower on the straights.",
              "High-downforce wings, as run at tight circuits: about a fifth more downforce."),
        gears("f1-gears-short", "Short gearing", 1.07,
              "A shorter final drive: harder acceleration, a lower top speed."),
        gears("f1-gears-long", "Long gearing", 0.94,
              "A longer final drive: a higher top speed, softer acceleration."),
        bias("f1-bias-front", "Brake bias forward", 1.06, 0.88,
             "More of the braking on the front wheels: stable under braking, but the fronts lock first."),
        bias("f1-bias-rear", "Brake bias rearward", 0.95, 1.12,
             "More of the braking on the rear wheels: the car turns in on the brakes, and can step out."),
        springs("f1-springs-stiff", "Stiff springs and bars", 1.2, 1.3, 1.1,
                "Stiffer springs and anti-roll bars: sharper and flatter, but harsher over bumps.",
                "A stiff setup, about a fifth up on springs and a third up on the bars."),
        springs("f1-springs-soft", "Soft springs and bars", 0.85, 0.75, 0.9,
                "Softer springs and anti-roll bars: more grip over bumps and kerbs, lazier in quick changes.",
                "A soft setup, about 15% down on springs and a quarter down on the bars."),
        diff("f1-diff-locked", "Locked differential", 0.7,
             "The rear wheels held closer together: strong traction out of slow corners, pushes on entry.",
             "A tighter limited-slip setting, as run for traction."),
        diff("f1-diff-open", "Open differential", 0.25,
             "The rear wheels freer to turn at their own speeds: the car rotates easily, wheelspin comes sooner.",
             "A looser limited-slip setting, as run for rotation."),
        compound("f1-tyres-soft", "Soft compound", 1.04, 1.05,
                 "Softer rubber: more grip, a little more rolling loss.",
                 "A softer compound: F1 compounds one step apart differ by roughly half a second a lap, "
                 "about 4% grip at these speeds. Wear is not modelled yet."),
        compound("f1-tyres-hard", "Hard compound", 0.96, 0.95,
                 "Harder rubber: less grip, a little less rolling loss.",
                 "A harder compound: F1 compounds one step apart differ by roughly half a second a lap, "
                 "about 4% grip at these speeds. Wear is not modelled yet."),
    ]


SHORT = {"f1-2025": "f1", "mazda-mx5-nd2-sport-6mt": "mx5", "hot-hatch-gti-mk8": "gti", "rotary-rx8": "rx8",
         "flat6-cayman-gt4": "gt4", "v8-gt-amg-gt": "amg", "v10-supercar-lfa": "lfa"}

if __name__ == "__main__":
    out = os.path.join(ROOT, "upgrades")
    shutil.rmtree(out, ignore_errors=True)
    files = []
    for u in build() + f1_setup():
        d = os.path.join(out, SHORT[u["fits"][0]])
        os.makedirs(d, exist_ok=True)
        p = os.path.join(d, u["id"] + ".json")
        with open(p, "w") as f:
            json.dump(u, f, indent=2)
            f.write("\n")
        files.append(os.path.relpath(p, ROOT))
    lines = ["// Generated by tools/upgrades.py: every upgrade file that ships with the game.",
             "pub const UPGRADES: &[&str] = &["]
    lines += [f'    include_str!("../../../{p}"),' for p in files]
    lines.append("];")
    with open(os.path.join(ROOT, "crates/web-sim/src/upgrades_list.rs"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print(f"{len(files)} upgrades")
