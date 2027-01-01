"""Renders docs/demo.mp4 and docs/demo.webp from the app's own frames, off screen and with made-up data.

    cargo build --profile veloce --features banco
    python docs/demo.py [seconds]        (needs numpy, pillow and ffmpeg)
"""
import os, subprocess, sys, threading
from concurrent.futures import ThreadPoolExecutor
from queue import Queue
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = os.path.join(ROOT, "target", "veloce", "liquid-notch.exe")
FPS, W, H, CW, CH = 60, 1600, 900, 1376, 600
X0 = (W - CW) // 2
CAPTIONS = [
    (0.3, 2.9, "LiquidNotch", "A liquid glass notch for Windows 11"),
    (3.4, 6.7, "A bubble for each agent", "Claude, Codex, Gemini: point at one to see what it's doing"),
    (7.3, 10.9, "A green dot when it's done", "It stays until you open that chat"),
    (11.6, 15.5, "It needs your OK?", "Read it and answer right there"),
    (16.2, 19.7, "It has a question?", "Pick an answer and keep going"),
    (20.3, 22.9, "One click", "and you're in that chat"),
    (24.3, 26.6, "Home", "What you picked for the pill, in large"),
    (27.2, 29.2, "Your AI limits", "How much is left, session and week"),
    (29.9, 32.6, "Controls", "Volume, mixer, mic, copy text from the screen"),
    (33.3, 35.4, "System", "Temperatures, load and the busiest programs"),
    (36.4, 40.1, "Now playing", "With lyrics in time, if you want them"),
    (40.7, 43.2, "Notifications", "They drop down from the notch"),
    (43.9, 46.4, "LiquidNotch", "Free and open source"),
]


def font(size, weight):
    f = ImageFont.truetype(os.path.join(ROOT, "risorse", "Inter.ttf"), size)
    axes = f.get_variation_axes()
    f.set_variation_by_axes([weight if b"eight" in a["name"] else min(max(size, a["minimum"]), a["maximum"]) for a in axes])
    return f


def premul(img):
    a = np.asarray(img.convert("RGBA")).astype(np.float32)
    a[..., :3] *= a[..., 3:] / 255
    return a[..., [2, 1, 0, 3]]


def caption(title, text):
    img = Image.new("RGBA", (W, 150), (255, 255, 255, 0))
    d = ImageDraw.Draw(img)
    d.text((W / 2, 46), title, font=font(46, 650), fill=(255, 255, 255, 255), anchor="mm")
    d.text((W / 2, 102), text, font=font(27, 450), fill=(255, 255, 255, 190), anchor="mm")
    return premul(img)


def pointer():
    k, s = 4, 1.75
    pts = [(0, 0), (0, 17), (3.9, 13.4), (6.5, 19.4), (9.1, 18.3), (6.6, 12.4), (12, 12.4)]
    pts = [((x + 6) * s * k, (y + 5) * s * k) for x, y in pts]
    size = (int(26 * s) * k, int(32 * s) * k)
    shadow = Image.new("RGBA", size, (0, 0, 0, 0))
    ImageDraw.Draw(shadow).polygon([(x, y + 1.5 * s * k) for x, y in pts], fill=(0, 0, 0, 110))
    img = shadow.filter(ImageFilter.GaussianBlur(1.6 * s * k))
    d = ImageDraw.Draw(img)
    d.polygon(pts, fill=(255, 255, 255, 255))
    d.line(pts + pts[:2], fill=(20, 20, 26, 255), width=int(1.2 * s * k), joint="curve")
    return premul(img.resize((size[0] // k, size[1] // k), Image.LANCZOS)), 6 * s, 5 * s


def over(frame, img, x, y, alpha=1.0):
    """Premultiplied BGRA over an opaque frame, clipped to it."""
    h, w = img.shape[:2]
    x1, y1, x2, y2 = max(x, 0), max(y, 0), min(x + w, W), min(y + h, H)
    if x2 <= x1 or y2 <= y1:
        return
    s = img[y1 - y:y2 - y, x1 - x:x2 - x].astype(np.float32) * alpha
    b = frame[y1:y2, x1:x2, :3]
    b[:] = np.minimum(s[..., :3] + b * (1 - s[..., 3:] / 255), 255).astype(np.uint8)


LW, LH = 400, 225
gx, gy = np.meshgrid(np.linspace(0, W / H, LW, dtype=np.float32), np.linspace(0, 1, LH, dtype=np.float32))


def wallpaper(t):
    """Slow colour clouds with a few bright ribbons, so that the glass has something to bend."""
    c = np.zeros((LH, LW, 3), np.float32) + np.array([16, 14, 30], np.float32)
    for (x, y, r, col, sp, ph) in [
        (0.35, 0.15, 0.50, (58, 84, 200), 0.31, 0.0), (1.40, 0.10, 0.46, (196, 84, 146), 0.27, 1.7),
        (0.10, 0.85, 0.55, (22, 128, 146), 0.23, 3.1), (1.65, 0.80, 0.50, (214, 128, 78), 0.29, 4.4), (0.90, 0.60, 0.42, (92, 62, 176), 0.35, 5.6)]:
        cx, cy = x + 0.13 * np.sin(t * sp + ph), y + 0.09 * np.cos(t * sp * 1.3 + ph)
        c += np.exp(-((gx - cx) ** 2 + (gy - cy) ** 2) / (r * r * 0.5))[..., None] * np.array(col, np.float32)
    for i in range(5):
        y = 0.10 + 0.17 * i + 0.11 * np.sin(gx * (1.9 + 0.2 * i) + t * (0.34 + 0.05 * i) + i * 1.3) + 0.05 * np.sin(gx * 4.3 - t * 0.4 + i)
        d = gy - y
        glow = np.where(d < 0, np.exp(-(d / 0.007) ** 2), np.exp(-d / 0.055))
        c += (glow * (0.20 + 0.05 * i))[..., None] * np.array([(150, 170, 255), (235, 150, 215), (140, 215, 235), (255, 190, 150), (180, 160, 255)][i], np.float32)
    c = 255 * (1 - np.exp(-c / 175))
    c += np.random.default_rng(7).uniform(-1, 1, c.shape)
    img = Image.fromarray(np.clip(c, 0, 255).astype(np.uint8)).resize((W, H), Image.BICUBIC)
    a = np.empty((H, W, 4), np.uint8)
    a[..., :3] = np.asarray(img)[..., ::-1]
    a[..., 3] = 255
    return a


def main():
    SECONDS = float(sys.argv[1]) if len(sys.argv) > 1 else 47.0
    OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(ROOT, "docs")
    os.makedirs(OUT, exist_ok=True)
    mp4 = os.path.join(OUT, "demo.mp4")
    app = subprocess.Popen([EXE, "--banco", os.path.join(OUT, "-"), OUT], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           env={**os.environ, "FILM": "1", "SCALA": "2"})
    enc = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
                            "-vf", "scale=out_color_matrix=bt709:out_range=tv", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv",
                            "-c:v", "libx264", "-preset", "medium", "-crf", "21", "-g", "120", "-threads", "6", "-movflags", "+faststart", mp4], stdin=subprocess.PIPE)
    n = int(SECONDS * FPS)
    queue, ahead, pool = Queue(4), Queue(8), ThreadPoolExecutor(5)

    def schedule():
        for i in range(n):
            # it ends where it started, so the loop has no jump
            ahead.put(pool.submit(wallpaper, 9 * np.sin(2 * np.pi * i / n)))

    def backgrounds():
        for _ in range(n):
            b = ahead.get().result()
            queue.put(b)
            app.stdin.write(b[:CH, X0:X0 + CW].tobytes())
        app.stdin.close()

    for job in (schedule, backgrounds):
        threading.Thread(target=job, daemon=True).start()
    texts = [(a, b, caption(t, s)) for a, b, t, s in CAPTIONS]
    arrow, ax, ay = pointer()
    for i in range(n):
        frame = queue.get()
        x, y, alpha, _, _ = np.frombuffer(app.stdout.read(20), np.float32)
        over(frame, np.frombuffer(app.stdout.read(CW * CH * 4), np.uint8).reshape(CH, CW, 4), X0, 0)
        t = i / FPS
        for a, b, img in texts:
            k = min((t - a) / 0.35, (b - t) / 0.3, 1)
            if k > 0:
                k = k * k * (3 - 2 * k)
                over(frame, img, 0, int(690 + 12 * (1 - k)), k)
        if alpha > 0.01:
            over(frame, arrow, int(round(x + X0 - ax)), int(round(y - ay)), float(alpha))
        enc.stdin.write(frame.tobytes())
    enc.stdin.close()
    enc.wait()
    # libwebp writes every frame whole: libwebp_anim leaves blocks of old frames behind on a background that moves
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", mp4, "-vf", "fps=20,scale=860:-2:flags=lanczos", "-c:v", "libwebp", "-lossless", "0",
                    "-q:v", "34", "-compression_level", "4", "-loop", "0", "-an", os.path.join(OUT, "demo.webp")], check=True)


if __name__ == "__main__":
    main()
