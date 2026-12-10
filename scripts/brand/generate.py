"""Draws the Vulna logo and writes every copy the repo uses.

The mark is a sphere of particles with a Saturn-like ring of three rows and a
gap between the inner row and the outer two. The wordmark is "vulna" in
capsule-shaped letters, drawn as a dashed outline.

    pip install shapely
    python3 scripts/brand/generate.py

It writes docs/brand/, panel/src/assets/brand/, site/src/assets/ and the demo
app's logo and favicon (crates/vulna-cli/demo/). Run it again after changing anything here and commit the output.
"""

import math
from pathlib import Path

from shapely.geometry import LineString
from shapely.ops import unary_union

ROOT = Path(__file__).resolve().parents[2]
CYAN = "#72e6ee"
INK = "#131419"
TEAL = "#1d8c96"
WHITE = "#ffffff"


def fmt(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s == "-0" else s


# ---------------------------------------------------------------- the mark
CX, CY = 160.0, 128.0


def sphere(n, radius, size, tilt=24):
    golden = math.pi * (3 - math.sqrt(5))
    t = math.radians(tilt)
    out = []
    for i in range(n):
        y = 1 - 2 * (i + 0.5) / n
        rr = math.sqrt(1 - y * y)
        x, z = rr * math.cos(golden * i), rr * math.sin(golden * i)
        y2 = y * math.cos(t) - z * math.sin(t)
        z2 = y * math.sin(t) + z * math.cos(t)
        depth = (z2 + 1) / 2
        out.append(dict(x=CX + x * radius, y=CY + y2 * radius, z=z2 * radius,
                        r=size * (0.33 + depth), op=0.25 + 0.75 * depth, ring=False))
    return out


def project(rad, th, incl=18, roll=-16):
    x0, z0 = rad * math.cos(th), rad * math.sin(th)
    i = math.radians(incl)
    y, z = z0 * math.sin(i), z0 * math.cos(i)
    p = math.radians(roll)
    return CX + x0 * math.cos(p) - y * math.sin(p), CY + x0 * math.sin(p) + y * math.cos(p), z


def ring(rad, n, size, op=1.0, phase=0.0):
    out = []
    for k in range(n):
        x, y, z = project(rad, 2 * math.pi * k / n + phase)
        depth = (z / rad + 1) / 2
        out.append(dict(x=x, y=y, z=z, r=size * (0.75 + 0.5 * depth),
                        op=op * (0.45 + 0.55 * depth), ring=True))
    return out


def mark_parts(small=False, medium=False):
    if medium:
        radius = 74
        parts = (sphere(84, radius, 3.9) + ring(104, 34, 3.4, 0.7) + ring(130, 42, 4.2)
                 + ring(148, 46, 3.6, 1, 0.05))
        halo = 3.4
    elif small:
        radius = 84
        parts = sphere(30, radius, 12) + ring(138, 22, 11.5)
        halo = 8
    else:
        radius = 74
        parts = (sphere(150, radius, 2.7) + ring(104, 52, 2.4, 0.7) + ring(130, 66, 3)
                 + ring(146, 74, 2.6, 1, 0.04))
        halo = 2.6
    return parts, radius, halo


def mark_body(color, mask_id, small=False, medium=False):
    """Returns (svg body, bbox). Ring particles behind the sphere are hidden;
    the ones in front cut a gap into the sphere through a mask, so the mark
    works on any background."""
    parts, radius, halo = mark_parts(small, medium)
    inside = lambda p, extra: math.hypot(p["x"] - CX, p["y"] - CY) < radius + extra
    shown = [p for p in parts if not (p["ring"] and p["z"] < 0 and inside(p, 3))]
    front = [p for p in shown if p["ring"] and p["z"] > 0 and inside(p, halo + 4)]
    back = [p for p in shown if p not in front]

    def dot(p):
        op = "" if p["op"] >= 0.995 else f' opacity="{fmt(p["op"])}"'
        return f'<circle cx="{fmt(p["x"])}" cy="{fmt(p["y"])}" r="{fmt(p["r"])}"{op}/>'

    xs = [p["x"] - p["r"] for p in shown] + [p["x"] + p["r"] for p in shown]
    ys = [p["y"] - p["r"] for p in shown] + [p["y"] + p["r"] for p in shown]
    box = (min(xs), min(ys), max(xs), max(ys))
    holes = "".join(f'<circle cx="{fmt(p["x"])}" cy="{fmt(p["y"])}" r="{fmt(p["r"] + halo)}"/>' for p in front)
    body = (f'<defs><mask id="{mask_id}" maskUnits="userSpaceOnUse" x="0" y="0" width="320" height="256">'
            f'<rect width="320" height="256" fill="#fff"/><g fill="#000">{holes}</g></mask></defs>'
            f'<g fill="{color}"><g mask="url(#{mask_id})">'
            + "".join(dot(p) for p in sorted(back, key=lambda p: p["z"]))
            + "</g>" + "".join(dot(p) for p in sorted(front, key=lambda p: p["z"])) + "</g>")
    return body, box


# ------------------------------------------------------------ the wordmark
def arc(cx, cy, r, a0, a1, n=40):
    return [(cx + r * math.cos(math.radians(a0 + (a1 - a0) * i / n)),
             cy + r * math.sin(math.radians(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


LETTERS = {
    "v": (80, [[(0, 0), (40, 100), (80, 0)]]),
    "u": (80, [[(0, 0), (0, 60)] + arc(40, 60, 40, 180, 0) + [(80, 0)], [(80, 0), (80, 100)]]),
    "l": (0, [[(0, -55), (0, 100)]]),
    "n": (80, [[(0, 100), (0, 40)] + arc(40, 40, 40, 180, 360) + [(80, 100)], [(0, 0), (0, 100)]]),
    "a": (80, [arc(40, 50, 40, 0, 360, 64), [(80, 12), (80, 100)]]),
}


def word_outline():
    x, shapes = 0, []
    for ch in "vulna":
        width, strokes = LETTERS[ch]
        for s in strokes:
            shapes.append(LineString([(px + x, py) for px, py in s])
                          .buffer(14, quad_segs=24, cap_style="round", join_style="round"))
        x += width + 50
    shape = unary_union(shapes).simplify(0.15)
    rings = []
    for poly in getattr(shape, "geoms", [shape]):
        rings += [poly.exterior, *poly.interiors]
    d = "".join("M" + "L".join(f"{fmt(x)},{fmt(y)}" for x, y in list(r.coords)[:-1]) + "Z" for r in rings)
    return d, shape.bounds


WORD_D, WORD_BOX = word_outline()


def word_body(color, stroke, dash, gap):
    return (f'<path d="{WORD_D}" fill="none" stroke="{color}" stroke-width="{fmt(stroke)}" '
            f'stroke-dasharray="{fmt(dash)} {fmt(gap)}" stroke-linecap="round" stroke-linejoin="round"/>')


# ----------------------------------------------------------------- files
def svg(view, body, title=None, extra=""):
    t = f"<title>{title}</title>" if title else ""
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"{extra}>{t}{body}</svg>\n')


def mark_file(color, mask_id="vulna-mark", small=False, title="Vulna"):
    body, (x0, y0, x1, y1) = mark_body(color, mask_id, small)
    pad = 2
    return svg(f"{fmt(x0 - pad)} {fmt(y0 - pad)} {fmt(x1 - x0 + 2 * pad)} {fmt(y1 - y0 + 2 * pad)}", body, title)


def lockup_file(color, px_height, mask_id="vulna-logo", title="Vulna", extra="", medium=False):
    """A mark and wordmark side by side. px_height is the height it is meant
    to be shown at, so the outline and its dashes stay the same on screen."""
    mbody, (mx0, my0, mx1, my1) = mark_body(color, mask_id, medium=medium)
    wx0, wy0, wx1, wy1 = WORD_BOX
    mh, mw = my1 - my0, mx1 - mx0
    wh = wy1 - wy0
    scale = mh / (wh * 1.32)  # wordmark units per mark unit
    total_h = mh
    unit = total_h / px_height  # mark units per screen pixel
    grow = 1 + max(0, px_height - 40) / 60
    stroke = (0.95 if px_height < 40 else 1.15) * unit * (1 + max(0, px_height - 40) / 80)
    word = word_body(color, stroke / scale, 4.2 * unit / scale * grow, 2.2 * unit / scale * grow)
    gap = mh * 0.12
    pad = stroke
    ww = (wx1 - wx0) * scale
    width = mw + gap + ww + 2 * pad
    wy = my0 + (mh - wh * scale) / 2
    body = (f'<g transform="translate({fmt(-mx0 + pad)} {fmt(-my0 + pad)})">{mbody}</g>'
            f'<g transform="translate({fmt(mw + gap + pad)} {fmt(wy - my0 + pad)}) scale({fmt(scale)}) '
            f'translate({fmt(-wx0)} {fmt(-wy0)})">{word}</g>')
    return svg(f"0 0 {fmt(width)} {fmt(total_h + 2 * pad)}", body, title, extra)


def favicon(bg=INK, color=CYAN):
    body, (x0, y0, x1, y1) = mark_body(color, "vulna-fav", small=True)
    w, h = x1 - x0, y1 - y0
    side = max(w, h) * 1.06
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    view = f"{fmt(cx - side / 2)} {fmt(cy - side / 2)} {fmt(side)} {fmt(side)}"
    rect = f'<rect x="{fmt(cx - side / 2)}" y="{fmt(cy - side / 2)}" width="{fmt(side)}" height="{fmt(side)}" rx="{fmt(side * 0.22)}" fill="{bg}"/>'
    return svg(view, rect + body)


def write(rel, text):
    p = ROOT / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)
    print(f"wrote {rel} ({len(text) // 1024} KB)")


if __name__ == "__main__":
    write("docs/brand/vulna-mark.svg", mark_file(CYAN))
    write("docs/brand/vulna-mark-dark.svg", mark_file(INK))
    write("docs/brand/vulna-mark-white.svg", mark_file(WHITE))
    write("docs/brand/vulna-mark-small.svg", mark_file(CYAN, small=True))
    write("docs/brand/vulna-logo.svg", lockup_file(CYAN, 72))
    write("docs/brand/vulna-logo-dark.svg", lockup_file(INK, 72))
    write("docs/brand/vulna-logo-white.svg", lockup_file(WHITE, 72))
    write("docs/brand/vulna-logo-readme.svg", lockup_file(CYAN, 64))
    write("docs/brand/vulna-logo-readme-light.svg", lockup_file(TEAL, 64))
    write("docs/brand/favicon.svg", favicon())
    # The panel, the site and the demo app show the logo at about 36 px.
    nav = lockup_file(CYAN, 36, "vulna-nav-logo", medium=True)
    write("panel/src/assets/brand/logo.svg", nav)
    write("panel/src/assets/brand/favicon.svg", favicon())
    write("panel/src/assets/brand/mark.svg", mark_file(CYAN, "vulna-panel-mark", small=True, title=None))
    write("site/src/assets/logo.svg", nav)
    write("site/src/assets/favicon.svg", favicon())
    write("crates/vulna-cli/demo/logo.svg", nav)
    write("crates/vulna-cli/demo/favicon.svg", favicon())
