"""Register transparent illustrated cast masters without recreating any character art.

Arguments: two 4×4 seated masters (columns = identities), two 4×4 walking masters
(rows = identities), one 4×4 passing-pose and one 4×4 conversation master (pairs
of front/back views per identity). Output is two small portable production atlases.
"""
import argparse
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter


def boundaries(im, vertical):
    length = im.height if vertical else im.width
    proj = im.resize((1, im.height) if vertical else (im.width, 1), Image.Resampling.BOX)
    density = list(proj.get_flattened_data() if hasattr(proj, "get_flattened_data") else proj.getdata())
    result = [0]
    for frac in (1, 2, 3):
        expected = length * frac // 4
        spread = length // 40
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


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("seated", nargs=2, type=Path)
    p.add_argument("walking", nargs=2, type=Path)
    p.add_argument("passing", type=Path)
    p.add_argument("standing", type=Path)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    seated = [grid(path) for path in args.seated]
    walking = [grid(path) for path in args.walking]
    passed, standing = grid(args.passing), grid(args.standing)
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
    args.out.mkdir(parents=True, exist_ok=True)
    torsos.save(args.out/"cast_seated.png", optimize=True)
    actors.save(args.out/"cast_walk.png", optimize=True)


if __name__ == "__main__":
    main()
