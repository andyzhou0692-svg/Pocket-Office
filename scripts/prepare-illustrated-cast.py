"""Register transparent illustrated cast masters without recreating any character art.

The original six masters supply the guest wardrobe. Named sheets append individual
desk and walk cycles without changing those bases. For example, in the atlas
directory run with --from-atlases . --resident Jess=jess-master.png --out .
Each resident sheet has 4 columns: contact / passing / opposite contact / standing
on front and rear rows, then typing / resting / hand raised / coffee on row 3.
"""
import argparse
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter


def boundaries(im, vertical, parts=4, *, generous=False):
    length = im.height if vertical else im.width
    proj = im.resize((1, im.height) if vertical else (im.width, 1), Image.Resampling.BOX)
    density = list(proj.get_flattened_data() if hasattr(proj, "get_flattened_data") else proj.getdata())
    result = [0]
    for frac in range(1, parts):
        expected = length * frac // parts
        spread = length // (parts * 5) if generous else length // 40
        result.append(min(range(expected-spread, expected+spread+1),
                          key=lambda i: (density[i], abs(i-expected))))
    return result + [length]


def grid(path):
    sheet = Image.open(path).convert("RGBA")
    alpha = sheet.getchannel("A").point(lambda v: 0 if v < 12 else v)
    sheet.putalpha(alpha)
    silhouette = alpha.point(lambda v: 255 if v >= 100 else 0)
    ys = boundaries(silhouette, True)
    rows = []
    for top, bottom in zip(ys, ys[1:]):
        row = sheet.crop((0, top, sheet.width, bottom))
        xs = boundaries(silhouette.crop((0, top, sheet.width, bottom)), False)
        images = []
        for left, right in zip(xs, xs[1:]):
            cel = row.crop((left, 0, right, row.height))
            # The registration mattes exclude a neighboring cuff or forelock that
            # nicks the cell boundary. Preserve the antialiasing on the main figure.
            a = cel.getchannel("A")
            solid = a.point(lambda v: 255 if v >= 90 else 0)
            x, y = cel.width//2, cel.height//2
            if solid.getpixel((x,y)) == 0:
                x = min((i for i in range(cel.width) if solid.getpixel((i,y))), key=lambda i: abs(x-i))
            ImageDraw.floodfill(solid, (x,y), 120)
            main = solid.point(lambda v: 255 if v == 120 else 0).filter(ImageFilter.MaxFilter(5))
            cel.putalpha(ImageChops.multiply(a, main))
            box = cel.getchannel("A").point(lambda v: 255 if v >= 70 else 0).getbbox()
            if not box:
                raise ValueError(f"empty sprite: {path}, ({left},{top})")
            images.append(cel.crop(box))
        rows.append(images)
    return rows


def fit(image, w, h):
    # Alpha-aware area sampling keeps ink edges clean on the dark blue office wall.
    k = min(w/image.width, h/image.height)
    return image.resize((round(image.width*k), round(image.height*k)), Image.Resampling.LANCZOS)


def register(image, cell, max_size, bottom):
    layer = Image.new("RGBA", cell)
    im = fit(image, *max_size)
    layer.alpha_composite(im, ((cell[0]-im.width)//2, bottom-im.height))
    return layer


def originals(masters):
    seated = [grid(path) for path in masters[:2]]
    walking = [grid(path) for path in masters[2:4]]
    passed, standing = (grid(path) for path in masters[4:])
    # Seated atlas = torso cutouts only. The original maple desktop/monitor/
    # chair is composed from a single shared approved station in Rust.
    torsos = Image.new("RGBA", (64*4, 66*7))
    for identity in range(7):
        for pose in range(4):
            src = seated[identity//4][pose][identity%4]
            tile = register(src, (64,66), (62,59), 66)
            torsos.alpha_composite(tile, (pose*64,identity*66))
    # Register directly at the full staged size; do not magnify a thumbnail.
    actors = Image.new("RGBA", (96*8,160*8))
    heights = [73,73,74,72,70,71,73,71]
    for identity in range(8):
        contact = walking[identity//4][identity%4]
        row, x = divmod(identity,2)
        srcs = [contact[0], passed[row][x*2], contact[1], standing[row][x*2],
                contact[2], passed[row][x*2+1], contact[3], standing[row][x*2+1]]
        for i, src in enumerate(srcs):
            tile = register(src, (96,160), (92,heights[identity]*2),156)
            actors.alpha_composite(tile, (i*96,identity*160))
    return torsos, actors


def resident_cels(path):
    sheet = Image.open(path).convert("RGBA")
    alpha = sheet.getchannel("A")
    if alpha.getextrema()[0] != 0:
        raise ValueError(f"{path}: expected transparent gutters")
    mask = alpha.point(lambda a: 255 if a >= 80 else 0)
    ys = boundaries(mask, True, 3, generous=True)
    frames = []
    for top, bottom in zip(ys, ys[1:]):
        band = mask.crop((0, top, sheet.width, bottom))
        xs = boundaries(band, False, generous=True)
        row = []
        for left, right in zip(xs, xs[1:]):
            cell = sheet.crop((left, top, right, bottom))
            box = cell.getchannel("A").point(lambda a: 255 if a >= 80 else 0).getbbox()
            if not box:
                raise ValueError(f"{path}: empty cell at {left}, {top}")
            row.append(cell.crop(box))
        frames.append(row)
    return frames


def append_residents(bases, previous, sheets):
    desk, walk = bases
    if desk.size != (256, (7+len(previous))*66) or walk.size != (768, (8+len(previous))*160):
        raise ValueError("unexpected baseline cast atlas dimensions")
    names = sorted(set(previous) | set(sheets))
    out_desk = Image.new("RGBA", (desk.width, (7+len(names))*66))
    out_walk = Image.new("RGBA", (walk.width, (8+len(names))*160))
    out_desk.paste(desk.crop((0, 0, desk.width, 7*66)), (0, 0))
    out_walk.paste(walk.crop((0, 0, walk.width, 8*160)), (0, 0))
    heights = {"Alison": 142, "Tom": 146, "Amy": 140, "Jess": 144, "Leo": 146}
    for i, name in enumerate(names):
        desk_y = (7+i)*66
        walk_y = (8+i)*160
        if name not in sheets:
            old = previous.index(name)
            out_desk.paste(desk.crop((0, (7+old)*66, desk.width, (8+old)*66)), (0, desk_y))
            out_walk.paste(walk.crop((0, (8+old)*160, walk.width, (9+old)*160)), (0, walk_y))
            continue
        front, back, upper = resident_cels(sheets[name])
        for j, src in enumerate(front + back):
            tile = register(src, (96, 160), (92, heights.get(name, 144)), 156)
            out_walk.paste(tile, (j*96, walk_y))
        for j, src in enumerate(upper):
            tile = register(src, (64, 66), (62, 59), 66)
            out_desk.paste(tile, (j*64, desk_y))
    return (out_desk, out_walk), names


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("masters", nargs="*", type=Path,
                   help="two seated, two walking, passing, standing (original masters)")
    p.add_argument("--from-atlases", type=Path, help="existing atlas directory instead of six masters")
    p.add_argument("--resident", action="append", default=[], metavar="NAME=FILE",
                   help="add or replace a 4×3 transparent sheet: front, back, seated rows")
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    files = ("cast_seated.png", "cast_walk.png")
    sheets = {}
    for spec in args.resident:
        name, sep, path = spec.partition("=")
        if not sep or not path or not name.isascii() or not name.isalpha() or name in sheets:
            p.error(f"invalid or repeated resident specification {spec!r}")
        sheets[name] = Path(path)
    previous = []
    manifest = "cast_profiles.txt"
    if args.from_atlases and not args.masters and sheets:
        bases = tuple(Image.open(args.from_atlases/f).convert("RGBA") for f in files)
        if (args.from_atlases/manifest).exists():
            previous = (args.from_atlases/manifest).read_text().splitlines()
    elif not args.from_atlases and len(args.masters) == 6:
        bases = originals(args.masters)
    else:
        p.error("supply six original masters, or --from-atlases with --resident")
    outputs, names = append_residents(bases, previous, sheets)
    args.out.mkdir(parents=True, exist_ok=True)
    for im, name in zip(outputs, files):
        im.save(args.out/name, optimize=True)
    (args.out/manifest).write_text("".join(n+"\n" for n in names))


if __name__ == "__main__":
    main()
