"""Register the three rows of the painted companion master to a common foot line."""
import sys
from pathlib import Path

from PIL import Image


def pack(source, dest):
    master = Image.open(source).convert("RGBA")
    rows, cols, width, height = 3, 4, 64, 52
    sheet = Image.new("RGBA", (cols * width, rows * height))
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
    pack(*sys.argv[1:])
