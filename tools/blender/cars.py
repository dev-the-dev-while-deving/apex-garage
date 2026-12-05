"""Shape data for the stock cars, and the command that models and exports them.

Run: python3 tools/blender/cars.py [car ...] [--out crates/render/assets] [--preview DIR]
(needs `pip install bpy`). Dimensions are the published ones; the station tables are traced from side,
front and rear photos used only as reference.

Body stations: x (m back from the bumper), bottom z, widest-point z, shoulder z, wing-top z, centre-top z,
then half-width shares at the widest point, the shoulder and the wing top.
Cabin stations: x, base z, roof z, base and roof half-width shares.
Pieces: "front"/"rear" strips seen from that end (y as half-width shares, z as low/high lines that can slope
from the inner to the outer end, pinch rounds the ends), "side" strips seen from the side (x range).
"""
import os
import sys

import bpy

sys.path.insert(0, os.path.dirname(__file__))
from carmodel import Car  # noqa: E402
from kit import Kit, build_piece  # noqa: E402

MX5 = dict(
    id="mx5", length=3.915, width=1.735, height=1.23, front_overhang=0.79, wheelbase=2.31, tyre_r=0.308,
    body=[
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
    ],
    scoop=(1.24, 2.75, 0.045),
    cabin=[
        (1.640, 0.830, 0.840, 0.88, 0.86),
        (2.070, 0.830, 1.210, 0.88, 0.63),
        (2.260, 0.830, 1.228, 0.88, 0.635),
        (2.520, 0.845, 1.195, 0.90, 0.63),
        (2.790, 0.862, 1.030, 0.90, 0.60),
        (2.950, 0.872, 0.885, 0.89, 0.58),
    ],
    glass=dict(roof="Soft", pillar="Dark", side=(2.06, 2.56)),
    pieces=[
        dict(at="front", cls="Head", y=(0.36, 0.97), dz=-0.08,
             shape=([(0, 0.585), (0.15, 0.56), (0.55, 0.552), (0.85, 0.575), (1, 0.62)],
                    [(0, 0.592), (0.12, 0.618), (0.5, 0.648), (0.82, 0.69), (0.94, 0.692), (1, 0.66)]),
             lamp=dict(drl=("top", 0.05, 0.9), units=(2, 0.25, 0.75, 0.16))),
        dict(at="front", cls="Grille", pair=False, y=(0, 0.64),
             shape=([(0, 0.26), (0.06, 0.2), (0.2, 0.18), (0.8, 0.18), (0.94, 0.2), (1, 0.26)],
                    [(0, 0.27), (0.1, 0.4), (0.3, 0.44), (0.5, 0.45), (0.7, 0.44), (0.9, 0.4), (1, 0.27)]),
             grille=dict(surround="Dark", pattern=("mesh", 16, 4))),
        dict(at="rear", cls="Tail", y=(0.45, 0.99), z=((0.705, 0.715), (0.80, 0.788)), pinch=0.3, dz=-0.05),
        dict(at="rear", cls="Plate", pair=False, y=(0, 0.30), z=(0.555, 0.665), off=0.006),
        dict(at="rear", cls="Dark", pair=False, y=(0, 0.80), z=(0.24, 0.37), off=0.003),
    ],
    mirror=(1.88, 0.875),
    exhausts=[(0.50, 0.25, 0.045), (-0.50, 0.25, 0.045)],
    kit={
        "intake-ducts": ("ducts", dict(x=0.45)),
        "intercooler": ("intercooler", dict(z=(0.22, 0.37), width=0.5)),
        "brakes-big": ("calipers", dict()),
        "lightroof": ("lightroof", dict()),
        "exhaust-stock": ("exhaust", dict(tips=[(0.50, 0.25, 0.045), (-0.50, 0.25, 0.045)])),
        "splitter-lip": ("splitter", dict(proud=0.03, depth=0.2, lip=True)),
        "ducktail": ("ducktail", dict(lift=0.045)),
        "wing-gt": ("wing", dict(chord=0.24, span=0.86, rise=0.20, angle=9, mount="swan")),
        "diffuser": ("diffuser", dict(fins=4, rise=0.14)),
        "bonnet-carbon": ("bonnet", dict(vents=1)),
        "flares": ("flares", dict(flare=0.035, rivets=True, cls="Paint")),
        "skirts": ("skirts", dict()),
        "exhaust-centre": ("exhaust", dict(tips=[(0.07, 0.24, 0.05), (-0.07, 0.24, 0.05)], cls="Satin")),
    },
)

GTI = dict(
    id="gti", length=4.287, width=1.789, height=1.457, front_overhang=0.90, wheelbase=2.631, tyre_r=0.3185,
    body=[
        (0.000, 0.30, 0.45, 0.62, 0.66, 0.66, 0.62, 0.56, 0.46),
        (0.050, 0.22, 0.44, 0.70, 0.745, 0.73, 0.84, 0.79, 0.66),
        (0.200, 0.18, 0.44, 0.78, 0.83, 0.80, 0.955, 0.925, 0.78),
        (0.500, 0.16, 0.45, 0.84, 0.885, 0.845, 0.995, 0.965, 0.82),
        (0.900, 0.16, 0.46, 0.87, 0.905, 0.875, 1.000, 0.970, 0.84),
        (1.300, 0.16, 0.46, 0.91, 0.935, 0.95, 0.990, 0.960, 0.85),
        (1.500, 0.16, 0.46, 0.93, 0.95, 0.99, 0.985, 0.955, 0.86),
        (2.200, 0.16, 0.46, 0.94, 0.955, 0.96, 0.985, 0.955, 0.88),
        (3.000, 0.17, 0.48, 0.96, 0.975, 0.97, 0.995, 0.965, 0.88),
        (3.531, 0.19, 0.50, 0.97, 0.985, 0.98, 1.000, 0.965, 0.87),
        (3.950, 0.26, 0.52, 0.96, 0.975, 0.97, 0.970, 0.920, 0.82),
        (4.200, 0.34, 0.55, 0.93, 0.95, 0.95, 0.900, 0.840, 0.74),
        (4.287, 0.42, 0.58, 0.88, 0.90, 0.90, 0.760, 0.700, 0.60),
    ],
    scoop=(1.35, 3.10, 0.02),
    cabin=[
        (1.500, 0.965, 0.975, 0.93, 0.91),
        (2.120, 0.955, 1.440, 0.93, 0.75),
        (2.600, 0.955, 1.457, 0.94, 0.76),
        (3.500, 0.965, 1.430, 0.95, 0.75),
        (3.950, 0.970, 1.360, 0.95, 0.72),
        (4.200, 0.950, 0.980, 0.93, 0.78),
    ],
    glass=dict(roof="Paint", pillar="Dark", side=(2.15, 3.80), rear=(3.94, 4.22)),
    pieces=[
        # Slim headlamps joined across the slim upper grille by a light bar.
        dict(at="front", cls="Head", y=(0.30, 0.95), dz=-0.1,
             shape=([(0, 0.71), (0.7, 0.712), (0.92, 0.72), (1, 0.75)],
                    [(0, 0.80), (0.45, 0.792), (0.8, 0.80), (0.95, 0.81), (1, 0.79)]),
             lamp=dict(drl=("top", 0.0, 1.0), units=(2, 0.35, 0.85, 0.14))),
        dict(at="front", cls="Grille", pair=False, y=(0, 0.32), z=(0.71, 0.80), off=0.004),
        dict(at="front", cls="Head", pair=False, y=(0, 0.30), z=(0.778, 0.79), off=0.006),
        # The wide honeycomb lower grille.
        dict(at="front", cls="Grille", pair=False, y=(0, 0.74),
             shape=([(0, 0.25), (0.04, 0.22), (0.96, 0.22), (1, 0.25)],
                    [(0, 0.27), (0.1, 0.46), (0.2, 0.5), (0.8, 0.5), (0.9, 0.46), (1, 0.27)]),
             grille=dict(surround="Dark", pattern=("mesh", 18, 4))),
        dict(at="front", cls="Red", pair=False, y=(0, 0.31), z=(0.712, 0.722), off=0.008),
        dict(at="rear", cls="Tail", y=(0.42, 0.98), z=((0.86, 0.85), (0.96, 0.95)), pinch=0.2, dz=-0.05),
        dict(at="rear", cls="Plate", pair=False, y=(0, 0.30), z=(0.66, 0.78), off=0.006),
        dict(at="rear", cls="Dark", pair=False, y=(0, 0.85), z=(0.26, 0.42), off=0.003),
    ],
    mirror=(1.64, 1.02),
    exhausts=[(0.55, 0.30, 0.045), (0.64, 0.30, 0.045), (-0.55, 0.30, 0.045), (-0.64, 0.30, 0.045)],
    boxes=[((3.88, 4.14), (-0.70, 0.70), (1.37, 1.41), "Paint")],
    kit={
        "intake-ducts": ("ducts", dict(x=0.55)),
        "intercooler": ("intercooler", dict(z=(0.25, 0.42), width=0.6)),
        "brakes-big": ("calipers", dict()),
        "lightroof": ("lightroof", dict()),
        "exhaust-stock": ("exhaust", dict(tips=[(0.55, 0.30, 0.045), (0.64, 0.30, 0.045), (-0.55, 0.30, 0.045), (-0.64, 0.30, 0.045)])),
        "roof-stock": ("box", dict(boxes=[((3.88, 4.14), (-0.70, 0.70), (1.37, 1.41), "Paint")])),
        "splitter-cs": ("splitter", dict(proud=0.05, depth=0.28, canards=1)),
        "roof-cs": ("roof_spoiler", dict(chord=0.34, drop=0.07)),
        "diffuser": ("diffuser", dict(fins=5, rise=0.15)),
        "skirts": ("skirts", dict()),
        "bonnet-carbon": ("bonnet", dict()),
        "exhaust-ti": ("exhaust", dict(tips=[(0.52, 0.29, 0.052), (0.66, 0.29, 0.052), (-0.52, 0.29, 0.052), (-0.66, 0.29, 0.052)], cls="Satin")),
    },
)

RX8 = dict(
    id="rx8", length=4.435, width=1.77, height=1.34, front_overhang=0.90, wheelbase=2.70, tyre_r=0.3295,
    body=[
        (0.000, 0.28, 0.40, 0.50, 0.53, 0.53, 0.46, 0.40, 0.32),
        (0.050, 0.21, 0.40, 0.57, 0.62, 0.60, 0.72, 0.66, 0.55),
        (0.200, 0.17, 0.40, 0.64, 0.72, 0.66, 0.92, 0.88, 0.74),
        (0.500, 0.16, 0.40, 0.69, 0.79, 0.70, 0.99, 0.96, 0.82),
        (0.900, 0.16, 0.41, 0.72, 0.82, 0.72, 1.00, 0.965, 0.84),
        (1.250, 0.16, 0.41, 0.77, 0.80, 0.78, 0.985, 0.955, 0.84),
        (1.740, 0.16, 0.42, 0.92, 0.95, 0.95, 0.965, 0.94, 0.86),
        (2.400, 0.17, 0.43, 0.95, 0.97, 0.97, 0.97, 0.945, 0.88),
        (3.000, 0.18, 0.45, 0.98, 1.00, 0.99, 0.99, 0.955, 0.88),
        (3.600, 0.20, 0.47, 1.00, 1.02, 1.00, 1.00, 0.96, 0.86),
        (4.000, 0.25, 0.50, 0.99, 1.01, 1.01, 0.96, 0.91, 0.80),
        (4.300, 0.33, 0.55, 0.95, 0.97, 0.98, 0.86, 0.80, 0.70),
        (4.435, 0.42, 0.60, 0.88, 0.91, 0.92, 0.66, 0.60, 0.50),
    ],
    scoop=(1.45, 3.20, 0.035),
    cabin=[
        (1.740, 0.970, 0.975, 0.90, 0.88),
        (2.420, 0.965, 1.310, 0.90, 0.72),
        (2.790, 0.970, 1.340, 0.91, 0.72),
        (3.330, 1.000, 1.260, 0.93, 0.70),
        (3.800, 1.010, 1.030, 0.92, 0.74),
    ],
    glass=dict(roof="Paint", pillar="Dark", side=(2.45, 3.30), rear=(3.32, 3.82)),
    pieces=[
        dict(at="front", cls="Head", y=(0.42, 0.96), dz=-0.25, px=0.18,
             shape=([(0, 0.64), (0.3, 0.6), (0.7, 0.62), (1, 0.68)],
                    [(0, 0.67), (0.25, 0.7), (0.75, 0.75), (0.95, 0.78), (1, 0.76)]),
             lamp=dict(drl=("bottom", 0.05, 0.95), units=(2, 0.2, 0.8, 0.2))),
        dict(at="front", cls="Grille", pair=False, y=(0, 0.42),
             shape=([(0, 0.32), (0.12, 0.25), (0.88, 0.25), (1, 0.32)],
                    [(0, 0.34), (0.12, 0.44), (0.5, 0.53), (0.88, 0.44), (1, 0.34)]),
             grille=dict(surround="Dark", pattern=("mesh", 10, 4))),
        dict(at="front", cls="Grille", y=(0.55, 0.86), z=(0.22, 0.36), pinch=0.2,
             grille=dict(pattern=("hslats", 1, "Satin"))),
        dict(at="side", cls="Dark", x=(1.30, 1.52), z=((0.58, 0.60), (0.70, 0.68)), pinch=0.2),
        dict(at="rear", cls="Tail", y=(0.45, 0.95), z=((0.84, 0.83), (0.94, 0.93)), pinch=0.45, dz=-0.05),
        dict(at="rear", cls="Plate", pair=False, y=(0, 0.30), z=(0.62, 0.74), off=0.006),
        dict(at="rear", cls="Dark", pair=False, y=(0, 0.85), z=(0.30, 0.45), off=0.003),
    ],
    mirror=(1.95, 1.02),
    exhausts=[(0.50, 0.30, 0.048), (-0.50, 0.30, 0.048)],
    kit={
        "intake-ducts": ("ducts", dict(x=0.55)),
        "intercooler": ("intercooler", dict(z=(0.28, 0.42), width=0.36)),
        "brakes-big": ("calipers", dict()),
        "lightroof": ("lightroof", dict()),
        "exhaust-stock": ("exhaust", dict(tips=[(0.50, 0.30, 0.048), (-0.50, 0.30, 0.048)])),
        "splitter-lip": ("splitter", dict(proud=0.03, depth=0.22, lip=True)),
        "wing-r": ("wing", dict(chord=0.22, span=0.84, rise=0.13, angle=7, mount="pedestal", plate=0.09)),
        "diffuser": ("diffuser", dict(fins=4, rise=0.13)),
        "skirts": ("skirts", dict()),
        "bonnet-vented": ("bonnet", dict(vents=2)),
        "flares": ("flares", dict(flare=0.03)),
        "exhaust-oval": ("exhaust", dict(tips=[(0.46, 0.30, 0.05), (-0.46, 0.30, 0.05)], oval=1.6, cls="Satin")),
    },
)

GT4 = dict(
    id="gt4", length=4.456, width=1.801, height=1.269, front_overhang=1.0, wheelbase=2.484, tyre_r=0.3395,
    liner_in=0.62,
    body=[
        (0.000, 0.14, 0.27, 0.42, 0.46, 0.46, 0.50, 0.44, 0.36),
        (0.080, 0.12, 0.27, 0.55, 0.62, 0.56, 0.80, 0.74, 0.64),
        (0.300, 0.11, 0.28, 0.63, 0.72, 0.62, 0.96, 0.92, 0.80),
        (0.650, 0.11, 0.29, 0.68, 0.79, 0.65, 1.00, 0.965, 0.84),
        (1.000, 0.11, 0.30, 0.71, 0.82, 0.67, 1.00, 0.97, 0.85),
        (1.250, 0.12, 0.30, 0.76, 0.80, 0.78, 0.975, 0.945, 0.84),
        (1.800, 0.12, 0.30, 0.82, 0.84, 0.84, 0.96, 0.935, 0.85),
        (2.400, 0.13, 0.31, 0.85, 0.87, 0.87, 0.965, 0.94, 0.87),
        (2.900, 0.14, 0.33, 0.92, 0.95, 0.92, 1.00, 0.97, 0.88),
        (3.484, 0.16, 0.35, 0.98, 1.01, 0.98, 1.00, 0.975, 0.88),
        (3.900, 0.19, 0.40, 0.97, 1.00, 0.99, 0.97, 0.93, 0.82),
        (4.250, 0.24, 0.45, 0.92, 0.95, 0.96, 0.88, 0.82, 0.72),
        (4.456, 0.30, 0.50, 0.85, 0.88, 0.90, 0.68, 0.62, 0.52),
    ],
    scoop=(1.60, 3.20, 0.06),
    cabin=[
        (1.250, 0.810, 0.825, 0.90, 0.88),
        (1.820, 0.815, 1.170, 0.90, 0.68),
        (2.320, 0.830, 1.269, 0.91, 0.68),
        (2.840, 0.880, 1.230, 0.93, 0.66),
        (3.300, 0.930, 1.080, 0.93, 0.70),
        (3.750, 0.970, 0.990, 0.92, 0.78),
    ],
    glass=dict(roof="Paint", pillar="Dark", side=(1.85, 2.85), rear=(2.84, 3.30)),
    pieces=[
        dict(at="front", cls="Head", y=(0.54, 0.94), dz=-0.5, px=0.32,
             shape=([(0, 0.67), (0.08, 0.63), (0.4, 0.615), (0.8, 0.64), (0.96, 0.68), (1, 0.71)],
                    [(0, 0.71), (0.1, 0.78), (0.45, 0.84), (0.8, 0.87), (0.96, 0.84), (1, 0.76)]),
             lamp=dict(drl=("mid", 0.4, 0.6), units=(4, 0.15, 0.85, 0.12), unit_v=(0.3, 0.7))),
        dict(at="front", cls="Grille", pair=False, y=(0, 0.28), z=(0.15, 0.36), pinch=0.2,
             grille=dict(pattern=("hslats", 2, "Satin"))),
        dict(at="front", cls="Grille", y=(0.42, 0.88), z=((0.15, 0.17), (0.40, 0.36)), pinch=0.2,
             grille=dict(pattern=("hslats", 2, "Satin"))),
        dict(at="side", cls="Grille", x=(2.70, 3.12), z=((0.42, 0.40), (0.62, 0.68)), pinch=0.15),
        dict(at="rear", cls="Tail", pair=False, y=(0, 0.95), z=(0.86, 0.885), off=0.006),
        dict(at="rear", cls="Tail", y=(0.62, 0.96), z=((0.80, 0.80), (0.90, 0.88)), pinch=0.2),
        dict(at="rear", cls="Plate", pair=False, y=(0, 0.28), z=(0.54, 0.66), off=0.006),
        dict(at="rear", cls="Dark", pair=False, y=(0, 0.90), z=(0.14, 0.36), off=0.003),
    ],
    mirror=(1.62, 0.93),
    exhausts=[(0.10, 0.29, 0.05), (-0.10, 0.29, 0.05)],
    boxes=[
        ((4.05, 4.36), (-0.80, 0.80), (1.14, 1.18), "Carbon"),
        ((4.00, 4.38), (0.80, 0.84), (1.04, 1.20), "Carbon"),
        ((4.00, 4.38), (-0.84, -0.80), (1.04, 1.20), "Carbon"),
        ((4.10, 4.18), (0.30, 0.34), (0.90, 1.15), "Carbon"),
        ((4.10, 4.18), (-0.34, -0.30), (0.90, 1.15), "Carbon"),
        ((-0.03, 0.30), (-0.82, 0.82), (0.10, 0.125), "Carbon"),
    ],
    kit={
        "intake-ducts": ("ducts", dict(x=3.55, y=0.3)),
        "intercooler": ("intercooler", dict(z=(0.19, 0.34), width=0.36, at=(-0.65, 0.65), fins=5)),
        "brakes-big": ("calipers", dict()),
        "lightroof": ("lightroof", dict()),
        "exhaust-stock": ("exhaust", dict(tips=[(0.10, 0.29, 0.05), (-0.10, 0.29, 0.05)])),
        "wing-stock": ("box", dict(boxes=[
            ((4.05, 4.36), (-0.80, 0.80), (1.14, 1.18), "Carbon"),
            ((4.00, 4.38), (0.80, 0.84), (1.04, 1.20), "Carbon"),
            ((4.00, 4.38), (-0.84, -0.80), (1.04, 1.20), "Carbon"),
            ((4.10, 4.18), (0.30, 0.34), (0.90, 1.15), "Carbon"),
            ((4.10, 4.18), (-0.34, -0.30), (0.90, 1.15), "Carbon")])),
        "splitter-stock": ("box", dict(boxes=[((-0.03, 0.30), (-0.82, 0.82), (0.10, 0.125), "Carbon")])),
        "wing-cs": ("wing", dict(x=3.98, chord=0.34, span=0.96, rise=0.30, angle=11, mount="swan", elements=2, plate=0.2)),
        "splitter-cs": ("splitter", dict(proud=0.09, depth=0.32, canards=2)),
        "diffuser": ("diffuser", dict(fins=6, rise=0.18, length=0.65)),
        "skirts": ("skirts", dict()),
        "bonnet-vented": ("bonnet", dict(vents=1)),
        "exhaust-ti": ("exhaust", dict(tips=[(0.09, 0.30, 0.062), (-0.09, 0.30, 0.062)], cls="Satin")),
    },
)

AMG = dict(
    id="amg", length=4.546, width=1.939, height=1.288, front_overhang=0.86, wheelbase=2.63, tyre_r=0.334,
    body=[
        (0.000, 0.24, 0.45, 0.60, 0.63, 0.63, 0.50, 0.44, 0.36),
        (0.060, 0.19, 0.44, 0.70, 0.74, 0.72, 0.78, 0.72, 0.60),
        (0.250, 0.17, 0.43, 0.80, 0.84, 0.79, 0.94, 0.90, 0.76),
        (0.550, 0.17, 0.42, 0.86, 0.90, 0.83, 0.99, 0.955, 0.80),
        (0.860, 0.17, 0.42, 0.88, 0.92, 0.86, 1.00, 0.965, 0.82),
        (1.300, 0.17, 0.42, 0.90, 0.91, 0.89, 0.985, 0.955, 0.80),
        (1.800, 0.17, 0.42, 0.93, 0.94, 0.94, 0.965, 0.94, 0.82),
        (2.300, 0.18, 0.42, 0.95, 0.96, 0.95, 0.96, 0.935, 0.84),
        (2.900, 0.19, 0.44, 0.98, 1.00, 0.98, 0.99, 0.955, 0.86),
        (3.490, 0.20, 0.46, 1.00, 1.03, 1.00, 1.00, 0.97, 0.84),
        (3.950, 0.21, 0.48, 0.98, 1.00, 0.99, 0.95, 0.90, 0.78),
        (4.300, 0.22, 0.50, 0.93, 0.95, 0.96, 0.86, 0.80, 0.70),
        (4.546, 0.26, 0.52, 0.86, 0.88, 0.89, 0.66, 0.60, 0.50),
    ],
    scoop=(1.40, 3.10, 0.03),
    cabin=[
        (1.780, 0.945, 0.955, 0.90, 0.88),
        (2.260, 0.945, 1.250, 0.90, 0.68),
        (2.490, 0.950, 1.288, 0.91, 0.68),
        (3.020, 0.970, 1.210, 0.93, 0.66),
        (3.620, 0.985, 1.040, 0.93, 0.70),
        (4.000, 0.990, 0.995, 0.92, 0.76),
    ],
    glass=dict(roof="Paint", pillar="Dark", side=(2.30, 3.05), rear=(3.02, 3.62)),
    pieces=[
        dict(at="front", cls="Head", y=(0.48, 0.96), dz=-0.3, px=0.25,
             shape=([(0, 0.68), (0.25, 0.71), (0.7, 0.77), (1, 0.82)],
                    [(0, 0.70), (0.12, 0.78), (0.5, 0.87), (0.85, 0.915), (1, 0.89)]),
             lamp=dict(drl=("top", 0.0, 1.0), units=(3, 0.2, 0.85, 0.12))),
        # Tall grille with its slats, intakes either side.
        dict(at="front", cls="Grille", pair=False, y=(0, 0.46),
             shape=([(0, 0.4), (0.05, 0.31), (0.12, 0.29), (0.88, 0.29), (0.95, 0.31), (1, 0.4)],
                    [(0, 0.42), (0.1, 0.6), (0.2, 0.66), (0.8, 0.66), (0.9, 0.6), (1, 0.42)]),
             grille=dict(surround="Chrome", pattern=("vslats", 15, "Chrome"))),
        dict(at="front", cls="Chrome", pair=False, y=(0, 0.42), z=(0.47, 0.49), off=0.008),
        dict(at="front", cls="Grille", y=(0.55, 0.90), z=((0.18, 0.20), (0.38, 0.34)), pinch=0.2,
             grille=dict(pattern=("hslats", 2, "Satin"))),
        dict(at="side", cls="Dark", x=(1.10, 1.42), z=((0.55, 0.56), (0.70, 0.66)), pinch=0.15),
        dict(at="rear", cls="Tail", y=(0.50, 0.96), z=((0.84, 0.83), (0.92, 0.90)), pinch=0.35, dz=-0.05),
        dict(at="rear", cls="Plate", pair=False, y=(0, 0.26), z=(0.60, 0.72), off=0.006),
        dict(at="rear", cls="Dark", pair=False, y=(0, 0.90), z=(0.20, 0.40), off=0.003),
    ],
    mirror=(2.00, 1.04),
    exhausts=[(0.55, 0.30, 0.045), (0.66, 0.30, 0.045), (-0.55, 0.30, 0.045), (-0.66, 0.30, 0.045)],
    boxes=[((4.30, 4.50), (-0.74, 0.74), (0.965, 1.005), "Paint")],
    kit={
        "intake-ducts": ("ducts", dict(x=0.55, y=0.28)),
        "intercooler": ("intercooler", dict(z=(0.31, 0.44), width=0.42)),
        "brakes-big": ("calipers", dict()),
        "lightroof": ("lightroof", dict()),
        "exhaust-stock": ("exhaust", dict(tips=[(0.55, 0.30, 0.045), (0.66, 0.30, 0.045), (-0.55, 0.30, 0.045), (-0.66, 0.30, 0.045)])),
        "wing-stock": ("box", dict(boxes=[((4.30, 4.50), (-0.74, 0.74), (0.965, 1.005), "Paint")])),
        "wing-twin": ("wing", dict(chord=0.32, span=0.92, rise=0.26, angle=10, mount="pedestal", elements=2, plate=0.2)),
        "splitter-cs": ("splitter", dict(proud=0.08, depth=0.30, canards=1)),
        "diffuser": ("diffuser", dict(fins=6, rise=0.17, length=0.6)),
        "skirts": ("skirts", dict()),
        "bonnet-vented": ("bonnet", dict(vents=2)),
        "flares": ("flares", dict(flare=0.035)),
        "exhaust-ti": ("exhaust", dict(tips=[(0.10, 0.30, 0.055), (-0.10, 0.30, 0.055)], cls="Satin")),
    },
)

LFA = dict(
    id="lfa", length=4.505, width=1.895, height=1.22, front_overhang=0.92, wheelbase=2.605, tyre_r=0.347,
    body=[
        (0.000, 0.13, 0.30, 0.50, 0.54, 0.54, 0.50, 0.44, 0.36),
        (0.070, 0.12, 0.29, 0.60, 0.66, 0.62, 0.78, 0.72, 0.62),
        (0.300, 0.12, 0.28, 0.68, 0.76, 0.70, 0.95, 0.91, 0.78),
        (0.620, 0.12, 0.28, 0.73, 0.82, 0.74, 0.995, 0.96, 0.82),
        (0.920, 0.13, 0.28, 0.76, 0.84, 0.76, 1.00, 0.97, 0.84),
        (1.250, 0.14, 0.29, 0.80, 0.84, 0.82, 0.985, 0.955, 0.82),
        (1.450, 0.15, 0.29, 0.85, 0.87, 0.88, 0.965, 0.94, 0.82),
        (2.000, 0.16, 0.29, 0.88, 0.90, 0.90, 0.95, 0.925, 0.84),
        (2.600, 0.16, 0.30, 0.92, 0.94, 0.93, 0.98, 0.95, 0.86),
        (3.100, 0.17, 0.32, 0.96, 0.99, 0.96, 1.00, 0.97, 0.86),
        (3.525, 0.19, 0.33, 0.97, 1.00, 0.98, 1.00, 0.97, 0.84),
        (3.950, 0.24, 0.38, 0.94, 0.97, 0.97, 0.95, 0.90, 0.78),
        (4.300, 0.30, 0.44, 0.90, 0.92, 0.93, 0.86, 0.80, 0.70),
        (4.505, 0.34, 0.48, 0.85, 0.87, 0.88, 0.70, 0.64, 0.54),
    ],
    scoop=(1.50, 3.20, 0.05),
    cabin=[
        (1.440, 0.900, 0.930, 0.90, 0.88),
        (1.930, 0.900, 1.180, 0.90, 0.68),
        (2.500, 0.900, 1.220, 0.91, 0.68),
        (2.970, 0.940, 1.130, 0.93, 0.68),
        (3.340, 0.970, 1.020, 0.93, 0.74),
        (3.600, 0.975, 0.985, 0.92, 0.78),
    ],
    glass=dict(roof="Carbon", pillar="Dark", side=(1.96, 2.95), rear=(2.96, 3.36)),
    pieces=[
        dict(at="front", cls="Head", y=(0.48, 0.95), dz=-0.3, px=0.22,
             shape=([(0, 0.62), (0.5, 0.635), (0.9, 0.66), (1, 0.69)],
                    [(0, 0.625), (0.3, 0.665), (0.75, 0.72), (0.93, 0.755), (1, 0.73)]),
             lamp=dict(drl=("bottom", 0.1, 1.0), units=(3, 0.25, 0.85, 0.11))),
        dict(at="front", cls="Grille", pair=False, y=(0, 0.56),
             shape=([(0, 0.2), (0.05, 0.15), (0.95, 0.15), (1, 0.2)],
                    [(0, 0.22), (0.12, 0.33), (0.3, 0.37), (0.7, 0.37), (0.88, 0.33), (1, 0.22)]),
             grille=dict(surround="Carbon", pattern=("mesh", 16, 3))),
        dict(at="front", cls="Grille", y=(0.62, 0.93),
             shape=([(0, 0.2), (0.5, 0.17), (1, 0.18)],
                    [(0, 0.24), (0.4, 0.36), (0.85, 0.46), (1, 0.42)]),
             grille=dict(surround="Carbon", pattern=("mesh", 6, 4))),
        dict(at="side", cls="Grille", x=(2.72, 3.20), z=((0.44, 0.40), (0.54, 0.64)), pinch=0.4),
        dict(at="rear", cls="Tail", y=(0.56, 0.94), z=((0.80, 0.78), (0.88, 0.88)), pinch=0.6, dz=-0.05),
        dict(at="rear", cls="Grille", y=(0.30, 0.74), z=((0.48, 0.50), (0.74, 0.72)), pinch=0.2),
        dict(at="rear", cls="Plate", pair=False, y=(0, 0.24), z=(0.58, 0.70), off=0.008),
        dict(at="rear", cls="Dark", pair=False, y=(0, 0.90), z=(0.14, 0.34), off=0.003),
    ],
    mirror=(1.72, 0.98),
    exhausts=[(0.0, 0.44, 0.045), (0.08, 0.36, 0.045), (-0.08, 0.36, 0.045)],
    boxes=[
        ((4.22, 4.45), (-0.78, 0.78), (0.98, 1.01), "Carbon"),
        ((-0.03, 0.30), (-0.84, 0.84), (0.09, 0.115), "Carbon"),
    ],
    kit={
        "intake-ducts": ("ducts", dict(x=0.6)),
        "intercooler": ("intercooler", dict(z=(0.18, 0.32), width=0.5)),
        "brakes-big": ("calipers", dict()),
        "lightroof": ("lightroof", dict()),
        "exhaust-stock": ("exhaust", dict(tips=[(0.0, 0.44, 0.045), (0.08, 0.36, 0.045), (-0.08, 0.36, 0.045)])),
        "wing-stock": ("box", dict(boxes=[((4.22, 4.45), (-0.78, 0.78), (0.98, 1.01), "Carbon")])),
        "splitter-stock": ("box", dict(boxes=[((-0.03, 0.30), (-0.84, 0.84), (0.09, 0.115), "Carbon")])),
        "wing-ring": ("wing", dict(chord=0.30, span=0.9, rise=0.24, angle=12, mount="pedestal", plate=0.16)),
        "splitter-ring": ("splitter", dict(proud=0.09, depth=0.32, canards=1)),
        "diffuser": ("diffuser", dict(fins=5, rise=0.18, length=0.6)),
        "skirts": ("skirts", dict()),
        "exhaust-ti": ("exhaust", dict(tips=[(0.0, 0.45, 0.055), (0.10, 0.36, 0.05), (-0.10, 0.36, 0.05)], cls="Satin")),
    },
)

ALL = {c["id"]: c for c in (MX5, GTI, RX8, GT4, AMG, LFA)}

if __name__ == "__main__":
    args = sys.argv[1:]
    out = "crates/render/assets"
    prev = None
    if "--out" in args:
        i = args.index("--out")
        out = args[i + 1]
        del args[i:i + 2]
    if "--preview" in args:
        i = args.index("--preview")
        prev = args[i + 1]
        del args[i:i + 2]
    look = None
    if "--look" in args:
        # Preview with these kit pieces fitted (comma-separated; "+lower=0.03" drops the body, "+track=0.03"
        # pushes the wheels out).
        i = args.index("--look")
        look = args[i + 1].split(",")
        del args[i:i + 2]
    listing = {}
    for name in args or list(ALL):
        car = Car(ALL[name])
        parts = car.build()
        nv, nt = car.export(parts, f"{out}/{name}.mesh")
        print(f"{name}: {nv} vertices, {nt} triangles")
        kit = Kit(car, parts[0], parts[1])
        pieces = {}
        os.makedirs(f"{out}/kit", exist_ok=True)
        for piece, spec in car.d.get("kit", {}).items():
            ob = build_piece(kit, spec)
            pieces[piece] = ob
            nv, nt = car.export([ob], f"{out}/kit/{name}-{piece}.mesh")
            print(f"  {piece}: {nv} vertices, {nt} triangles")
            listing.setdefault(name, []).append(piece)
        if prev:
            opts = dict(track=0.0, lower=0.0)
            if True:
                look = look or []
                fitted = [p for p in look if not p.startswith("+")]
                for p in look:
                    if p.startswith("+"):
                        k, v = p[1:].split("=")
                        opts[k] = float(v)
                groups = {p.split("-")[0] for p in fitted}
                for piece, ob in pieces.items():
                    if piece in fitted or (piece.endswith("-stock") and piece.split("-")[0] not in groups):
                        continue
                    bpy.data.objects.remove(ob)
                for ob in list(bpy.context.scene.objects):
                    ob.location.z -= opts["lower"]
            car.preview(prev, name + ("-kit" if any(not p.startswith("+") for p in look) else ""), track=opts["track"])

    if not args and out == "crates/render/assets":
        # The game's table of kit pieces, so the renderer compiles every piece in.
        variant = dict(mx5="Roadster", gti="HotHatch", rx8="Rotary", gt4="FlatSix", amg="V8Gt", lfa="V10")
        lines = ["// Generated by tools/blender/cars.py: each stock car's kit pieces (see kit.py).",
                 "use crate::bodies::Detailed;", "",
                 "/// A car's kit pieces by name, with their meshes.",
                 "pub fn kit_pieces(which: Detailed) -> &'static [(&'static str, &'static [u8])] {",
                 "    match which {"]
        for name, pieces in listing.items():
            lines.append(f"        Detailed::{variant[name]} => &[")
            for p in pieces:
                lines.append(f'            ("{p}", include_bytes!("../assets/kit/{name}-{p}.mesh")),')
            lines.append("        ],")
        lines += ["    }", "}"]
        with open("crates/render/src/kit_list.rs", "w") as f:
            f.write("\n".join(lines) + "\n")
