"""Composes the Microsoft Store screenshots (1920x1080) from the app's own frames, drawn off screen with made-up data.

    cargo build --profile veloce --features banco
    python store/screenshots.py          (needs numpy and pillow; writes store/listing)
"""
import os, pathlib, subprocess, sys, tempfile
import numpy as np
from PIL import Image, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "docs"))
import demo

W, H, CW, CH = 1920, 1080, 1376, 600
X0 = (W - CW) // 2
EXE = ROOT / "target" / "veloce" / "island.exe"
SHOTS = [
    ("ch_comando", "Answer your AI agent from the notch", "Read the command, then Allow or Deny"),
    ("ch_file", "See what changes before you say yes", "The removed and added lines, right there"),
    ("bolle_tante", "A bubble for each agent", "Working, done, or waiting for you"),
    ("media_apri", "Your music, in reach", "Anything Windows can play"),
    ("sistema", "Your PC at a glance", "Temperatures, load and the busiest programs"),
]


def main():
    out = ROOT / "store" / "listing"
    out.mkdir(parents=True, exist_ok=True)
    wall = Image.fromarray(demo.wallpaper(2.0)[..., [2, 1, 0]]).resize((W, H), Image.BICUBIC)
    behind = np.asarray(wall.crop((X0, 0, X0 + CW, CH)).convert("RGBA"))[..., [2, 1, 0, 3]]
    with tempfile.TemporaryDirectory() as tmp:
        pathlib.Path(tmp, "behind.bgra").write_bytes(behind.tobytes())
        for i, (name, title, text) in enumerate(SHOTS, 1):
            # SOLO draws just that page: all of them would take far longer
            subprocess.run([str(EXE), "--banco", os.path.join(tmp, "behind.bgra"), tmp],
                           env={**os.environ, "NOVITA": "1", "SCALA": "2", "SOLO": name}, check=True)
            shot = wall.copy()
            shot.paste(Image.open(os.path.join(tmp, f"{name}.png")).convert("RGB"), (X0, 0))
            d = ImageDraw.Draw(shot)
            d.text((W / 2, 800), title, font=demo.font(64, 650), fill="white", anchor="mm")
            d.text((W / 2, 880), text, font=demo.font(36, 450), fill=(214, 220, 240), anchor="mm")
            shot.save(out / f"screenshot-{i}.png", optimize=True)


if __name__ == "__main__":
    main()
