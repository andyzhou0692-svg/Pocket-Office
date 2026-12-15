"""Register companion walk cycles, optionally replacing only the regular pets."""
import argparse
from itertools import groupby
from pathlib import Path

from PIL import Image


def pack_corgi_actions(source, dest):
    """Register by the transparent gutters: a tail may cross its nominal grid cell."""
    master = Image.open(source).convert("RGBA")
    cols, rows, width, height, pad = 4, 3, 64, 52, 2
    frames = []
    for row in range(rows):
        line = master.crop((0, row * master.height // rows, master.width,
                            (row + 1) * master.height // rows))
        mask = line.getchannel("A").point(lambda a: 255 if a >= 110 else 0)
        occupied, _ = mask.getprojection()
        columns = []
        for present, group in groupby(range(line.width), key=lambda x: occupied[x]):
            if present:
                span = list(group)
                columns.append((span[0], span[-1] + 1))
        if len(columns) != cols:
            raise ValueError(f"Corgi action row {row} has {len(columns)} silhouettes")
        for left, right in columns:
            cell = line.crop((left, 0, right, line.height))
            frames.append(cell.crop(mask.crop((left, 0, right, line.height)).getbbox()))
    # One scale across all twelve cels: flopping onto its side should shorten
    # the dog, not expand its head to fill the now-empty top of the cell.
    scale = min((width - 2 * pad) / max(f.width for f in frames),
                (height - 2 * pad) / max(f.height for f in frames))
    sheet = Image.new("RGBA", (cols * width, rows * height))
    for idx, frame in enumerate(frames):
        cel = frame.resize((round(frame.width * scale), round(frame.height * scale)),
                           Image.Resampling.LANCZOS)
        sheet.alpha_composite(cel, (idx % cols * width + (width - cel.width) // 2,
                                    (idx // cols + 1) * height - pad - cel.height))
    sheet.save(Path(dest), optimize=True)


def pack(source, dest, pets_only=False):
    master = Image.open(source).convert("RGBA")
    cols, width, height = 4, 64, 52
    rows = 2 if pets_only else 3
    size = (cols * width, 3 * height)
    sheet = Image.open(dest).convert("RGBA") if pets_only else Image.new("RGBA", size)
    if sheet.size != size:
        raise ValueError("Unexpected registered companion atlas size")
    if pets_only:
        # OpenClaw's third row is a live status mascot, not an office pet.
        sheet.paste((0, 0, 0, 0), (0, 0, sheet.width, rows * height))
    for row in range(rows):
        frames = []
        for col in range(cols):
            cel = master.crop((col * master.width // cols, row * master.height // rows,
                               (col + 1) * master.width // cols, (row + 1) * master.height // rows))
            box = cel.getchannel("A").point(lambda a: 255 if a >= 110 else 0).getbbox()
            if not box:
                raise ValueError(f"Empty companion at {col},{row}")
            frames.append(cel.crop(box))
        scale = min((width - 4) / max(f.width for f in frames),
                    (height - 4) / max(f.height for f in frames))
        for col, frame in enumerate(frames):
            cel = frame.resize((round(frame.width * scale), round(frame.height * scale)),
                               Image.Resampling.LANCZOS)
            sheet.alpha_composite(cel, (col * width + (width - cel.width) // 2,
                                        (row + 1) * height - 2 - cel.height))
    sheet.save(Path(dest), optimize=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("dest", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--corgi-actions", action="store_true",
                      help="register a separate three-row corgi acting sheet")
    mode.add_argument("--pets-only", action="store_true",
                        help="replace gray cat and corgi; retain the destination's lobster")
    args = parser.parse_args()
    if args.corgi_actions:
        pack_corgi_actions(args.source, args.dest)
    else:
        pack(args.source, args.dest, args.pets_only)
