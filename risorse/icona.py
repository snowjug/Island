"""Builds risorse/icona.ico, docs/icon.png and the Store logos from icona.svg and icona-piccola.svg.

    python risorse/icona.py        (needs Pillow and Microsoft Edge)
"""
import os, pathlib, subprocess, tempfile
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
EDGE = os.path.join(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"), r"Microsoft\Edge\Application\msedge.exe")


def render(svg, tmp):
    png = pathlib.Path(tmp) / (svg.stem + ".png")
    # Edge's helper processes can keep a captured pipe open, so its output is dropped
    subprocess.run([EDGE, "--headless=new", "--disable-gpu", "--no-first-run", f"--user-data-dir={tmp}\\edge", "--hide-scrollbars",
                    "--default-background-color=00000000", "--window-size=1024,1024", f"--screenshot={png}", svg.as_uri()],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=90)
    return Image.open(png).convert("RGBA")


def main():
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        big, small = render(ROOT / "risorse" / "icona.svg", tmp), render(ROOT / "risorse" / "icona-piccola.svg", tmp)
    assert big.size == (1024, 1024) and big.getpixel((0, 0))[3] == 0, "expected a transparent 1024 px render"

    def at(n):
        return (small if n <= 40 else big).resize((n, n), Image.LANCZOS)

    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    at(256).save(ROOT / "risorse" / "icona.ico", sizes=[(n, n) for n in sizes], append_images=[at(n) for n in sizes[:-1]])
    at(256).save(ROOT / "docs" / "icon.png", optimize=True)
    assets = ROOT / "store" / "Assets"
    assets.mkdir(parents=True, exist_ok=True)
    for name, n in [("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150)]:
        at(n).save(assets / f"{name}.png", optimize=True)
    listing = ROOT / "store" / "listing"
    listing.mkdir(parents=True, exist_ok=True)
    at(300).save(listing / "logo-300.png", optimize=True)


if __name__ == "__main__":
    main()
