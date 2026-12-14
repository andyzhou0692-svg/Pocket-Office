"""Prepare small authored overlays; the supplied original Waterfront room remains immutable.

Inputs: the pre-furnishing waterfront-studio.png and waterfront-props.png from
the approved studio art, and the isolated, transparent market display artwork.
The regular office floor uses fitout.png. The market overlay is the earlier
trading-room study; the live trading floor and executive gallery now use their
own full room paintings, with workstations placed by the renderer.
"""
import argparse
from pathlib import Path

from PIL import Image


def prepare(painting, props, market, out):
    width, height = 1120, 720
    source = Image.open(painting).convert("RGB")
    scaled_h = round(source.height * width / source.width)
    resized = source.resize((width, scaled_h), Image.Resampling.BICUBIC)
    margin = (scaled_h - height) // 2
    original = resized.crop((0, margin, width, margin + height))
    repairs = Image.new("RGBA", (width, height))
    # These are bounds of the six painted empty desks, seven contact shadows
    # and the board in the original studio. Leave its glass, millwork, dining
    # table, library, copier and plant completely alone.
    boxes = [(318 + dx, 291 + dy, 466 + dx, 391 + dy)
             for dy in (0, 252) for dx in (0, 296, 504)]
    boxes += [(478, 214, 582, 335), (526, 503, 674, 552)]
    for box in boxes:
        repairs.paste(original.crop(box), box[:2])

    # Move the actual easel to the conference wing, clear of chair silhouettes.
    props = Image.open(props).convert("RGBA")
    board = props.crop((0, 0, props.width // 3, props.height))
    board = board.crop(board.getchannel("A").point(lambda a: 255 if a >= 32 else 0).getbbox())
    board = board.resize((67, round(67 * board.height / board.width)), Image.Resampling.LANCZOS)
    repairs.alpha_composite(board, (150, 307 - board.height))
    out.mkdir(exist_ok=True, parents=True)
    repairs.save(out / "fitout.png", optimize=True)

    case = Image.open(market).convert("RGBA")
    box = case.getchannel("A").point(lambda a: 255 if a >= 128 else 0).getbbox()
    case = case.crop(box)
    case = case.resize((400, round(400 * case.height / case.width)), Image.Resampling.LANCZOS)
    case.save(out / "market.png", optimize=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("painting", "props", "market", "out"):
        parser.add_argument(key, type=Path)
    args = parser.parse_args()
    prepare(args.painting, args.props, args.market, args.out)
