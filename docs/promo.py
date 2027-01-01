"""Renders the short video for social posts, made for phones: tight framing, big captions right under the notch.

    cargo build --profile veloce --features banco
    python docs/promo.py promo|update|reply out.mp4 [first second] [last second]        (needs numpy, pillow and ffmpeg)
"""
import os, re, subprocess, sys, threading
from concurrent.futures import ThreadPoolExecutor
from queue import Queue
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont
import demo

FPS, W, CW, CH, CROP = 60, 1376, 1376, 600, 16
LEAD = 2.5  # played and thrown away, so that it starts with something already happening
# name: length, height, then (from, to, title, text)
VIDEOS = {
    "promo": (24.0, 960, [
        (-1.0, 2.6, "A liquid glass notch", "for Windows 11"),
        (2.9, 4.7, "Lyrics in time", "Spotify, browsers and other players"),
        (5.2, 6.9, "Everything at a glance", "You choose what it shows"),
        (7.6, 9.7, "Your controls", "Volume, mic, night light and more"),
        (10.4, 11.9, "Your AI limits", "See how much is left"),
        (13.2, 16.3, "It glows when an agent", "is waiting for you"),
        (17.5, 19.5, "Notifications", "drop right out of it"),
        (19.9, 22.3, "LiquidNotch", "Free and open source, on GitHub"),
        (22.9, 99.0, "A liquid glass notch", "for Windows 11"),
    ]),
    "update": (17.55, 720, [
        (-1.0, 2.4, "Your agent needs you?", "The notch lights up"),
        (2.9, 4.5, "It stays lit", "until you answer"),
        (5.1, 6.5, "And when it's done", "you'll know"),
        (7.3, 9.9, "In the terminal too", "Claude Code, Codex, Gemini CLI and more"),
        (12.1, 14.4, "Nothing gets covered", "Your music and stats stay in sight"),
        (15.2, 16.95, "LiquidNotch 1.1", "Free and open source, on GitHub"),
        (17.2, 99.0, "Your agent needs you?", "The notch lights up"),
    ]),
    "reply": (18.0, 1040, [
        (-1.0, 2.2, "How does it know", "when an agent needs you?"),
        (2.6, 5.1, "Claude Code, Codex", "They fire a hook when they ask you"),
        (5.5, 7.9, "Antigravity", "It says so in the terminal's title"),
        (8.3, 10.3, "T3 Code", "It keeps open questions on your PC"),
        (10.8, 13.0, "Click the one you want", "and you're in that chat"),
        (13.4, 15.3, "Answer it", "and it leaves the list"),
        (15.7, 17.4, "LiquidNotch", "Free and open source, on GitHub"),
        (17.7, 99.0, "How does it know", "when an agent needs you?"),
    ]),
}
demo.gx, demo.gy = np.meshgrid(np.linspace(0.08, 1.68, demo.LW, dtype=np.float32), np.linspace(0, 1, demo.LH, dtype=np.float32))


def caption(title, text):
    img = Image.new("RGBA", (W, 220), (0, 0, 0, 0))
    lines = [(74, title, demo.font(76, 700), 255), (154, text, demo.font(44, 550), 226)]
    d = ImageDraw.Draw(img)
    for y, s, f, _ in lines:
        d.text((W / 2, y), s, font=f, fill=(8, 6, 20, 190), anchor="mm")
    img = img.filter(ImageFilter.GaussianBlur(11))
    d = ImageDraw.Draw(img)
    for y, s, f, a in lines:
        t = Image.new("RGBA", img.size, (255, 255, 255, 0))
        ImageDraw.Draw(t).text((W / 2, y), s, font=f, fill=(255, 255, 255, a), anchor="mm")
        img = Image.alpha_composite(img, t)
    return demo.premul(img)


# "reply": the windows behind the notch, one per agent
AMBER, WHITE, GREY, GREEN = (255, 190, 110), (236, 236, 244), (150, 150, 166), (130, 220, 160)
WW, WH, WX, WY = 1000, 392, 116, 424
# logo, tab title, tab title while it waits, what is on screen, the question, how the notch gets to know
WINDOWS = {
    "claude": ("claude", "Claude Code", None, "website", [("Bash command", GREY), ("npm run build", WHITE), ("Do you want to proceed?", GREY), ("❯ 1. Yes", AMBER), ("  2. No", WHITE)], "hook: PermissionRequest"),
    "codex": ("openai", "Codex", None, "shop-api", [("Would you like to run this command?", GREY), ("$ npm test", WHITE), ("› 1. Yes, proceed", AMBER), ("  2. No, do something else", WHITE)], "hook: PermissionRequest"),
    "agy": ("antigravity", "Antigravity CLI · Release notes", "⚑ 1 needs you · Antigravity CLI · Release notes", "", [("Run this command?", GREY), ("git tag v1.1.1", WHITE), ("> 1. Yes, run command", AMBER), ("  2. No, cancel", WHITE)], None),
    "done": ("antigravity", "Antigravity CLI · Release notes", None, "", [("● Ran (git tag v1.1.1)", GREEN), ("  Tag created. The notes are ready.", WHITE), (">", GREY)], None),
    "t3": ("claude", "T3 Code · Settings page", None, "", [("Which layout do you prefer?", WHITE), ("  1. Sidebar", AMBER), ("  2. Tabs on top", WHITE)], "question: pending"),
}
# (from, window): the last one that started is in front. The prompt shows up a moment later, then the notch hears about it
FRONT = [(-9.0, "claude"), (2.7, "codex"), (5.6, "agy"), (8.4, "t3"), (11.8, "agy"), (13.75, "done"), (17.45, "claude")]
SIGNALS = [(-0.3, "claude"), (2.95, "codex"), (5.95, "agy"), (8.65, "t3"), (17.7, "claude")]


def mono(size, bold=False):
    return ImageFont.truetype(f"C:/Windows/Fonts/consola{'b' if bold else ''}.ttf", size)


def symbols(d, xy, s, f, fill):
    """Consolas has no flag: that one comes from Segoe UI Symbol."""
    x, y = xy
    for part in re.split("([⚑❯])", s):
        g = ImageFont.truetype("C:/Windows/Fonts/seguisym.ttf", f.size) if part in ("⚑", "❯") else f
        d.text((x, y), part, font=g, fill=fill, anchor="lm")
        x += d.textlength(part, font=g)
    return x


def window(name, asks):
    logo, title, waiting, folder, lines, how = WINDOWS[name]
    pad, k = 50, 2
    size = (WW + 2 * pad, WH + 2 * pad)
    box = (pad, pad, pad + WW, pad + WH)
    img = Image.new("RGBA", size, (0, 0, 0, 0))
    ImageDraw.Draw(img).rounded_rectangle((box[0], box[1] + 14, box[2], box[3] + 14), 24, fill=(0, 0, 0, 150))
    img = img.filter(ImageFilter.GaussianBlur(20))
    shape = Image.new("RGBA", (size[0] * k, size[1] * k), (0, 0, 0, 0))
    d = ImageDraw.Draw(shape)
    d.rounded_rectangle([v * k for v in box], 22 * k, fill=(17, 16, 25, 255), outline=(74, 72, 92, 255), width=2 * k)
    d.rounded_rectangle([v * k for v in (pad + 2, pad + 2, pad + WW - 2, pad + 62)], 20 * k, fill=(33, 31, 45, 255))
    d.rectangle([v * k for v in (pad + 2, pad + 40, pad + WW - 2, pad + 62)], fill=(33, 31, 45, 255))
    for i in range(3):
        x = pad + WW - 34 - 34 * i
        d.ellipse([v * k for v in (x - 7, pad + 25, x + 7, pad + 39)], fill=(84, 82, 102, 255))
    img = Image.alpha_composite(img, shape.resize(size, Image.LANCZOS))
    px = np.fromfile(os.path.join(demo.ROOT, "risorse", "loghi", logo + ".bgra"), np.uint8).reshape(64, 64, 4).astype(np.float32)
    px[..., :3] = np.minimum(px[..., :3] * 255 / np.maximum(px[..., 3:], 1), 255)
    img.alpha_composite(Image.fromarray(px[..., [2, 1, 0, 3]].astype(np.uint8)).resize((36, 36), Image.LANCZOS), (pad + 20, pad + 14))
    d = ImageDraw.Draw(img)
    flag = asks and waiting
    f = mono(25, True)
    if flag:
        w = d.textlength("⚑ 1 needs you", font=f)
        d.rounded_rectangle((pad + 62, pad + 10, pad + 62 + w + 26, pad + 54), 12, fill=(92, 66, 38), outline=AMBER, width=2)
        symbols(d, (pad + 74, pad + 32), "⚑ 1 needs you", f, AMBER)
        d.text((pad + 62 + w + 42, pad + 32), waiting.split(" · ", 1)[1], font=f, fill=GREY, anchor="lm")
    else:
        d.text((pad + 70, pad + 32), title + (" · " + folder if folder else ""), font=f, fill=WHITE, anchor="lm")
    if asks:
        for i, (s, c) in enumerate(lines):
            symbols(d, (pad + 36, pad + 108 + 56 * i), s, mono(33, c == AMBER), c)
        if how:
            g = mono(25, True)
            w = d.textlength(how, font=g)
            q = (pad + WW - 28 - w - 36, pad + WH - 76, pad + WW - 28, pad + WH - 26)
            d.rounded_rectangle(q, 25, fill=(92, 66, 38), outline=AMBER, width=2)
            d.text(((q[0] + q[2]) / 2, (q[1] + q[3]) / 2), how, font=g, fill=AMBER, anchor="mm")
    else:
        d.text((pad + 36, pad + 108), "Working…", font=mono(33), fill=GREY, anchor="lm")
    return demo.premul(img), pad


def spark():
    y, x = np.mgrid[-40:41, -40:41].astype(np.float32)
    r = np.sqrt(x * x + y * y)
    a = np.clip(np.exp(-(r / 13) ** 2) * 0.75 + np.clip(9 - r, 0, 1), 0, 1)
    return np.dstack([a * 150, a * 212, a * 255, a * 255])


def desk():
    """Draws the windows of the "reply" video at a given time."""
    ready = {(n, a): window(n, a) for n in WINDOWS for a in (False, True)}
    light = spark()
    shift = {"claude": (0, 0), "codex": (22, 8), "agy": (-20, 14), "done": (-20, 14), "t3": (14, 4)}
    ease = lambda v: 1 - (1 - min(max(v, 0), 1)) ** 3

    def draw(frame, t, bottom):
        i = max(k for k, (a, _) in enumerate(FRONT) if t >= a)
        for k in (i - 1, i):
            if k < 0:
                continue
            start, n = FRONT[k]
            age = t - start
            if k < i and t - FRONT[i][0] > 0.6:
                continue
            asks = n == "done" or start < 0 or age > 0.28 or k < i or start > 11
            img, pad = ready[n, asks]
            still = n == "done" or start < 0
            e = 1 if still else ease(age / 0.38)
            demo.over(frame, img, WX - pad + shift[n][0], WY - pad + shift[n][1] + int(round(46 * (1 - e))), 1 if still else min(age / 0.1, 1))
        for a, n in SIGNALS:
            k = (t - a) / 0.42
            if 0 < k < 1:
                k = k * k * (3 - 2 * k)
                x0, y0 = (WX + 150, WY + 46) if n == "agy" else (WX + WW - 200, WY + WH - 52)
                x, y = x0 + (CW // 2 - x0) * k, y0 + (bottom - 8 - y0) * k
                for j in range(5):
                    b = max(k - 0.035 * j, 0)
                    demo.over(frame, light, int(x0 + (CW // 2 - x0) * b) - 40, int(y0 + (bottom - 8 - y0) * b) - 40, 1 - 0.19 * j)
    return draw


def main():
    name, out = sys.argv[1:3]
    length, H, captions = VIDEOS[name]
    demo.W, demo.H = W, H
    first, last = (float(sys.argv[i]) if len(sys.argv) > i else v for i, v in ((3, 0.0), (4, length)))
    app = subprocess.Popen([demo.EXE, "--banco", os.path.join(os.path.dirname(os.path.abspath(out)), "-"), os.path.dirname(os.path.abspath(out))],
                           stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={**os.environ, "FILM": name, "SCALA": "2"})
    enc = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
                            "-vf", f"crop={W - 2 * CROP}:{H}:{CROP}:0,scale=out_color_matrix=bt709:out_range=tv", "-pix_fmt", "yuv420p", "-colorspace", "bt709",
                            "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", "-c:v", "libx264", "-preset", "medium", "-crf", "16",
                            "-g", "60", "-threads", "6", "-movflags", "+faststart", out], stdin=subprocess.PIPE)
    n = int((LEAD + last) * FPS)
    queue, ahead, pool = Queue(4), Queue(8), ThreadPoolExecutor(5)

    def schedule():
        for i in range(n):
            ahead.put(pool.submit(demo.wallpaper, 6 * np.sin(2 * np.pi * (i / FPS - LEAD) / length)))

    def backgrounds():
        for _ in range(n):
            b = ahead.get().result()
            queue.put(b)
            app.stdin.write(b[:CH].tobytes())
        app.stdin.close()

    for job in (schedule, backgrounds):
        threading.Thread(target=job, daemon=True).start()
    texts = [(a, b, caption(t, s)) for a, b, t, s in captions]
    arrow, ax, ay = demo.pointer()
    windows = desk() if name == "reply" else None
    for i in range(n):
        frame = queue.get()
        x, y, alpha, _, bottom = np.frombuffer(app.stdout.read(20), np.float32)
        notch = np.frombuffer(app.stdout.read(CW * CH * 4), np.uint8).reshape(CH, CW, 4)
        t = i / FPS - LEAD
        if t < first:
            continue
        if windows:
            windows(frame, t, bottom)
        demo.over(frame, notch, 0, 0)
        for a, b, img in texts:
            k = min((t - a) / 0.28, (b - t) / 0.22, 1)
            if k > 0:
                k = k * k * (3 - 2 * k)
                demo.over(frame, img, 0, int(round((WY + WH + 6 if windows else bottom + 26) + 14 * (1 - k))), k)
        if alpha > 0.01:
            demo.over(frame, arrow, int(round(x - ax)), int(round(y - ay)), float(alpha))
        enc.stdin.write(frame.tobytes())
    enc.stdin.close()
    enc.wait()


main()
