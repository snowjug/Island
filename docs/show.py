"""Renders the presentation video: the app's own frames, a camera that moves in on the details, captions and sound.

    cargo build --profile veloce --features banco
    python docs/show.py out.mp4                  (needs numpy, pillow and ffmpeg)
    python docs/show.py out.png 1.5 9 14.2       only those seconds, side by side
"""
import os, subprocess, sys, threading
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from queue import Queue
import numpy as np
from PIL import Image, ImageDraw, ImageFilter
import demo, show_sound

FPS, W, H, LEAD, LENGTH = 60, 1440, 1080, 2.5, 33.6
CANVAS_W, CANVAS_H, K = 688, 300, 3          # the notch's own canvas, and how many pixels per unit it is drawn at
NW, NH = CANVAS_W * K, CANVAS_H * K
SW, SH = 1180.0, 664.0                       # the made-up screen it hangs from, in the same units; x = 0 is its middle
demo.W, demo.H = W, H

# from, to, chip, title, text
CAPTIONS = [
    (0.15, 3.0, "", "Your agent needs an OK?", "Answer it from the top of your screen"),
    (3.6, 7.0, "", "One bubble per agent", "Claude, Codex, Gemini and more"),
    (7.45, 9.95, "", "Lyrics in time", "Spotify, browsers and other players"),
    (10.35, 11.95, "", "The whole player", "One move of the mouse away"),
    (12.5, 16.1, "New in 1.6.1", "Throw notifications away", "Drag, flick, gone"),
    (16.9, 20.8, "New in 1.6.1", "Turn the timer", "Like the one in your kitchen"),
    (21.7, 24.5, "New in 1.6.1", "Controls with some give", "Pull too far and they stretch"),
    (25.6, 26.9, "", "Your AI limits", "See how much is left"),
    (27.1, 28.5, "", "Everything at a glance", "You choose what it shows"),
]
END = 29.9
# from, how many units fit across, where the middle is, where the top is
CAMERA = [
    (-9, 690, 0, 0), (-0.3, 545, 0, 0), (2.5, 690, 0, 0), (7.1, 520, 0, 0), (8.55, 690, 0, 0), (12.6, 660, 0, 0), (16.3, 690, 0, 0),
    (17.1, 490, -103, 16), (20.95, 690, 0, 0), (21.75, 490, -103, 12), (24.65, 690, 0, 0), (28.65, 1290, 0, -(1290 * H / W - SH) / 2),
]
LW, LH = 480, 270
demo.LW, demo.LH = LW, LH
gx, gy = np.meshgrid(np.linspace(0, SW / SH, LW, dtype=np.float32), np.linspace(0, 1, LH, dtype=np.float32))


def wallpaper(t):
    """The same clouds and ribbons as the demo, kept small and in floating point: every shot takes its own cut."""
    c = np.zeros((LH, LW, 3), np.float32) + np.array([16, 14, 30], np.float32)
    for (x, y, r, col, sp, ph) in [
        (0.35, 0.15, 0.50, (58, 84, 200), 0.31, 0.0), (1.40, 0.10, 0.46, (196, 84, 146), 0.27, 1.7),
        (0.10, 0.85, 0.55, (22, 128, 146), 0.23, 3.1), (1.65, 0.80, 0.50, (214, 128, 78), 0.29, 4.4), (0.90, 0.60, 0.42, (92, 62, 176), 0.35, 5.6)]:
        cx, cy = x + 0.13 * np.sin(t * sp + ph), y + 0.09 * np.cos(t * sp * 1.3 + ph)
        c += np.exp(-((gx - cx) ** 2 + (gy - cy) ** 2) / (r * r * 0.5))[..., None] * np.array(col, np.float32)
    for i in range(5):
        y = 0.10 + 0.17 * i + 0.11 * np.sin(gx * (1.9 + 0.2 * i) + t * (0.34 + 0.05 * i) + i * 1.3) + 0.05 * np.sin(gx * 4.3 - t * 0.4 + i)
        d = gy - y
        glow = np.where(d < 0, np.exp(-(d / 0.009) ** 2), np.exp(-d / 0.055))
        c += (glow * (0.18 + 0.05 * i))[..., None] * np.array([(150, 170, 255), (235, 150, 215), (140, 215, 235), (255, 190, 150), (180, 160, 255)][i], np.float32)
    c = 255 * (1 - np.exp(-c / 175))
    return [Image.fromarray(c[..., i]) for i in (2, 1, 0)]


def cut(small, x0, y0, x1, y1, w, h, noise):
    """A piece of the wallpaper, in units, as an opaque BGRA picture."""
    box = ((x0 + SW / 2) / SW * LW, y0 / SH * LH, (x1 + SW / 2) / SW * LW, y1 / SH * LH)
    out = np.empty((h, w, 4), np.uint8)
    for i, p in enumerate(small):
        out[..., i] = np.clip(np.asarray(p.resize((w, h), Image.BICUBIC, box=box)) + noise[:h, :w], 0, 255)
    out[..., 3] = 255
    return out


def smooth(k):
    k = min(max(k, 0.0), 1.0)
    return k * k * (3 - 2 * k)


def words(chip, title, text):
    """Each word on its own picture with its own shadow: (picture, x, y, order)."""
    out = []

    def put(s, f, x, y, alpha, order):
        w, pad = f.getlength(s), 40
        img = Image.new("RGBA", (int(w) + 2 * pad, f.size * 2 + 2 * pad), (0, 0, 0, 0))
        at = (pad, img.height / 2)
        ImageDraw.Draw(img).text(at, s, font=f, fill=(8, 6, 20, 175), anchor="lm")
        img = img.filter(ImageFilter.GaussianBlur(12))
        top = Image.new("RGBA", img.size, (255, 255, 255, 0))
        ImageDraw.Draw(top).text(at, s, font=f, fill=(255, 255, 255, alpha), anchor="lm")
        out.append((demo.premul(Image.alpha_composite(img, top)), int(round(x - pad)), int(round(y - img.height / 2)), order))

    top = 76 if chip else 0
    n = 0
    if chip:
        f = demo.font(33, 650)
        w = int(f.getlength(chip)) + 56
        s = 3
        img = Image.new("RGBA", (w * s, 60 * s), (0, 0, 0, 0))
        ImageDraw.Draw(img).rounded_rectangle((s, s, w * s - s, 60 * s - s), 30 * s, fill=(255, 255, 255, 46), outline=(255, 255, 255, 120), width=2 * s)
        img = img.resize((w, 60), Image.LANCZOS)
        t = Image.new("RGBA", img.size, (255, 255, 255, 0))
        ImageDraw.Draw(t).text((w / 2, 30), chip, font=f, fill=(255, 255, 255, 255), anchor="mm")
        out.append((demo.premul(Image.alpha_composite(img, t)), (W - w) // 2, 0, 0))
        n = 1
    size = 100
    while demo.font(size, 700).getlength(title) > W - 150:
        size -= 2
    for s, f, y, a in ((title, demo.font(size, 700), top + 56, 255), (text, demo.font(52, 550), top + 146, 232)):
        x = (W - f.getlength(s)) / 2
        for i, word in enumerate(s.split(" ")):
            put(word, f, x + f.getlength(" ".join(s.split(" ")[:i]) + (" " if i else "")), y, a, n)
            n += 1
        n += 1
    return out, top + 180


def monitor():
    """What surrounds the screen when the camera moves away. Two pixels per unit."""
    k, w, h = 2, 1700, 1290
    x0, y0 = (w - SW) / 2, (h - SH) / 2
    r = lambda g: [v * k for v in (x0 - g, y0 - g, x0 + SW + g, y0 + SH + g)]
    yy, xx = np.mgrid[0:h // 10, 0:w // 10].astype(np.float32)
    g = np.exp(-(((xx - w / 20) / 62) ** 2 + ((yy - h / 20) / 44) ** 2))[..., None]
    back = Image.fromarray(np.clip(np.array([13, 12, 20]) + g * np.array([58, 48, 92]), 0, 255).astype(np.uint8)).resize((w * k, h * k), Image.BICUBIC).convert("RGBA")
    dark = Image.new("RGBA", back.size, (0, 0, 0, 0))
    b = r(12)
    ImageDraw.Draw(dark).rounded_rectangle((b[0], b[1] + 50, b[2], b[3] + 50), 40 * k, fill=(0, 0, 0, 190))
    back = Image.alpha_composite(back, dark.filter(ImageFilter.GaussianBlur(56)))
    d = ImageDraw.Draw(back)
    d.rounded_rectangle(r(11), 29 * k, fill=(96, 94, 112, 255))
    d.rounded_rectangle(r(10), 28 * k, fill=(10, 10, 14, 255))
    hole = Image.new("L", back.size, 255)
    ImageDraw.Draw(hole).rounded_rectangle(r(0), 18 * k, fill=0)
    a = np.asarray(back).astype(np.float32)
    m = np.asarray(hole).astype(np.float32)[..., None] / 255
    out = np.concatenate([a[..., 2::-1] * m, m * 255], 2)
    return Image.fromarray(out.astype(np.uint8), "CMYK"), k, w / 2, y0


def end_card():
    icon = Image.open(os.path.join(demo.ROOT, "docs", "icon.png")).convert("RGBA").resize((190, 190), Image.LANCZOS)
    f, g, u = demo.font(118, 700), demo.font(48, 550), demo.font(42, 600)
    out = []
    pad = Image.new("RGBA", (290, 290), (0, 0, 0, 0))
    pad.alpha_composite(icon, (50, 50))
    out.append((demo.premul(pad), (W - 290) // 2, 270, 0))
    for s, font, y, a, o in (("LiquidNotch", f, 588, 255, 3), ("Free and open source, for Windows 11", g, 684, 235, 5), ("github.com/snowjug/Island", u, 768, 255, 7)):
        w = int(font.getlength(s)) + 120
        img = Image.new("RGBA", (w, 200), (0, 0, 0, 0))
        ImageDraw.Draw(img).text((w / 2, 100), s, font=font, fill=(8, 6, 20, 190), anchor="mm")
        img = img.filter(ImageFilter.GaussianBlur(12))
        if o == 7:
            pill = Image.new("RGBA", (w * 2, 400), (0, 0, 0, 0))
            ImageDraw.Draw(pill).rounded_rectangle((44, 128, w * 2 - 44, 272), 72, fill=(255, 255, 255, 42), outline=(255, 255, 255, 110), width=3)
            img = Image.alpha_composite(img, pill.resize(img.size, Image.LANCZOS))
        t = Image.new("RGBA", img.size, (255, 255, 255, 0))
        ImageDraw.Draw(t).text((w / 2, 100), s, font=font, fill=(255, 255, 255, a), anchor="mm")
        out.append((demo.premul(Image.alpha_composite(img, t)), (W - w) // 2, y - 100, o))
    return out


class Follow:
    """A critically damped spring: no overshoot, the camera must not wobble."""
    def __init__(self, v, answer):
        self.v, self.s, self.w = v, 0.0, 2 * np.pi / answer

    def step(self, to, dt=1 / FPS):
        for _ in range(4):
            self.s += (self.w ** 2 * (to - self.v) - 2 * self.w * self.s) * dt / 4
            self.v += self.s * dt / 4
        return self.v


def main():
    out, stills = sys.argv[1], [float(v) for v in sys.argv[2:]]
    out = os.path.abspath(out)
    here = os.path.dirname(out)
    app = subprocess.Popen([demo.EXE, "--banco", os.path.join(here, "-"), here], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={**os.environ, "FILM": "show", "SCALA": str(K)})
    n = int(((max(stills) + 0.02 if stills else LENGTH) + LEAD) * FPS)
    rng = np.random.default_rng(7)
    noise = rng.uniform(0, 1, (max(H, NH), max(W, NW))).astype(np.float32)
    small, ahead, pool = Queue(12), Queue(10), ThreadPoolExecutor(10)

    def back(i):
        s = wallpaper(6 * np.sin(2 * np.pi * (i / FPS - LEAD) / LENGTH))
        return s, cut(s, -CANVAS_W / 2, 0, CANVAS_W / 2, CANVAS_H, NW, NH, noise).tobytes()

    def feed():
        for i in range(n):
            ahead.put(pool.submit(back, i))

    def send():
        for _ in range(n):
            s, b = ahead.get().result()
            small.put(s)
            app.stdin.write(b)
        app.stdin.close()

    for job in (feed, send):
        threading.Thread(target=job, daemon=True).start()

    texts = [(a, b, *words(c, t, s)) for a, b, c, t, s in CAPTIONS]
    frame_img, fk, fx, fy = monitor()
    card = end_card()
    arrow, ax, ay = demo.pointer()
    arrow = Image.fromarray(np.clip(arrow, 0, 255).astype(np.uint8), "CMYK")

    def compose(t, s, px, x, y, alpha, view, mid, top, cap_y, low):
        z = W / view
        x0, y0, x1, y1 = mid - view / 2, top, mid + view / 2, top + H / z
        inside = x0 >= -SW / 2 and x1 <= SW / 2 and y0 >= 0
        if inside:
            f = cut(s, x0, y0, x1, y1, W, H, noise)
        else:
            f = np.zeros((H, W, 4), np.uint8)
            a, b, c, d = max(x0, -SW / 2), max(y0, 0), min(x1, SW / 2), min(y1, SH)
            # whole pixels, then the cut follows them
            pa, pb, pc, pd = int(round((a - x0) * z)), int(round((b - y0) * z)), int(round((c - x0) * z)), int(round((d - y0) * z))
            f[pb:pd, pa:pc] = cut(s, a, b, c, d, pc - pa, pd - pb, noise)
        # the notch, drawn larger than needed and brought to the size of the shot
        nx, ny = (-CANVAS_W / 2 - x0) * z, -y0 * z
        ox, oy = int(np.floor(nx)), int(np.floor(ny))
        nw, nh = int(np.ceil(CANVAS_W * z)) + 1, int(np.ceil(min(CANVAS_H, low + 45) * z)) + 1  # nothing to draw further down
        sx, sy = max(0, -ox), max(0, -oy)
        ex, ey = min(nw, W - ox), min(nh, H - oy)
        box = [(sx + ox - nx) / z * K, (sy + oy - ny) / z * K, (ex + ox - nx) / z * K, (ey + oy - ny) / z * K]
        lim = [max(box[0], 0), max(box[1], 0), min(box[2], NW), min(box[3], NH)]
        img = Image.fromarray(px, "CMYK").resize((ex - sx, ey - sy), Image.LANCZOS if z < K else Image.BICUBIC, box=lim)
        demo.over(f, np.asarray(img), ox + sx, oy + sy)
        if not inside:
            q = frame_img.resize((W, H), Image.BILINEAR, box=((x0 + fx) * fk, (y0 + fy) * fk, (x1 + fx) * fk, (y1 + fy) * fk))
            demo.over(f, np.asarray(q), 0, 0)
        for a, b, ws, _ in texts:
            if a <= t < b:
                gone = smooth((b - t) / 0.24)
                for img, wx, wy, o in ws:
                    k = 1 - (1 - min(max((t - a - 0.055 * o) / 0.42, 0), 1)) ** 3
                    if k * gone > 0.01:
                        demo.over(f, img, wx, wy + int(round(cap_y + 30 * (1 - k) - 14 * (1 - gone))), k * gone)
        if t >= END:
            for img, wx, wy, o in card:
                k = 1 - (1 - min(max((t - END - 0.07 * o) / 0.6, 0), 1)) ** 3
                if k > 0.01:
                    demo.over(f, img, wx, wy + int(round(34 * (1 - k))), k)
        if alpha > 0.01:
            m = 0.62 * z / 2.1 + 0.62
            size = (int(round(arrow.width * m)), int(round(arrow.height * m)))
            q = np.asarray(arrow.resize(size, Image.LANCZOS))
            demo.over(f, q, int(round((x - CANVAS_W / 2 - x0) * z - ax * m)), int(round((y - y0) * z - ay * m)), alpha)
        return f

    enc = None
    if not stills:
        sound = os.path.join(here, "show.wav")
        show_sound.write(sound, LENGTH)
        enc = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-i", sound,
                                "-vf", "scale=out_color_matrix=bt709:out_range=tv", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
                                "-color_range", "tv", "-c:v", "libx264", "-profile:v", "high", "-preset", "medium", "-crf", "16", "-g", "60", "-threads", "8",
                                "-c:a", "aac", "-b:a", "192k", "-shortest", "-movflags", "+faststart", out], stdin=subprocess.PIPE)
    view, mid, top, low = Follow(CAMERA[0][1], 0.95), Follow(0, 0.95), Follow(0, 0.95), Follow(300, 0.3)
    going, kept = deque(), []
    wanted = {int(round((s + LEAD) * FPS)) for s in stills}

    def finish():
        f = going.popleft().result()
        if enc:
            enc.stdin.write(f.tobytes())
        else:
            kept.append(f)

    for i in range(n):
        s = small.get()
        x, y, alpha, _, bottom = np.frombuffer(app.stdout.read(20), np.float32)
        px = np.frombuffer(app.stdout.read(NW * NH * 4), np.uint8).reshape(NH, NW, 4)
        t = i / FPS - LEAD
        _, v, c, y0 = [k for k in CAMERA if t >= k[0]][-1]
        # it never stands completely still
        view.step(v - 5 * np.sin(t * 0.7)); mid.step(c); top.step(y0)
        z = W / view.v
        tall = next((h for a, b, _, h in texts if a <= t < b), 180)
        cap = min(max(low.step((bottom / K - top.v) * z + 62), 235), H - 70 - tall)
        if t < 0 or (stills and i not in wanted):
            continue
        going.append(pool.submit(compose, t, s, px, x / K, y / K, float(alpha), view.v, mid.v, top.v, cap, bottom / K))
        while len(going) > 12:
            finish()
    while going:
        finish()
    if enc:
        enc.stdin.close()
        enc.wait()
    else:
        cols = min(len(kept), 4)
        rows = -(-len(kept) // cols)
        sheet = Image.new("RGB", (cols * W // 2, rows * H // 2))
        for i, f in enumerate(kept):
            sheet.paste(Image.fromarray(f[..., 2::-1]).resize((W // 2, H // 2), Image.LANCZOS), (i % cols * W // 2, i // cols * H // 2))
        sheet.save(out)
    app.kill()


main()
