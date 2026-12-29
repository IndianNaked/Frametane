"""Draws the Frametane logo: every file of media/icons, from one geometry.

Usage: python scripts/make-icons.py   (needs Pillow)
"""

from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "media" / "icons"
SIDE = 1024
LEAN = 0.2
INK_TOP, INK_BOTTOM = (0xD2, 0xFF, 0x3C), (0x7E, 0xE0, 0x12)
BACK_TOP, BACK_BOTTOM = (0x24, 0x29, 0x33), (0x0D, 0x0F, 0x14)

# An F leaning forward: its top bar breaks into frames that thin out as they
# speed away, its middle one is a play mark. Points before leaning.
FULL = [
    [(252, 250), (560, 250), (560, 386), (392, 386), (392, 790), (252, 790)],
    [(596, 250), (680, 250), (680, 386), (596, 386)],
    [(716, 250), (762, 250), (762, 386), (716, 386)],
    [(798, 250), (820, 250), (820, 386), (798, 386)],
]
PLAY = [(434, 446), (650, 556), (434, 666)]
# At a few pixels the thin frames would only be a haze.
SMALL = [
    [(210, 200), (590, 200), (590, 366), (386, 366), (386, 840), (210, 840)],
    [(652, 200), (800, 200), (800, 366), (652, 366)],
]
SMALL_PLAY = [(452, 446), (716, 584), (452, 722)]


def leaned(points):
    return [(x + LEAN * (520 - y), y) for x, y in points]


def shapes(small):
    bars, play = (SMALL, SMALL_PLAY) if small else (FULL, PLAY)
    return [leaned(bar) for bar in bars] + [leaned(play)]


def ramp(size, top, bottom):
    column = Image.new("RGB", (1, size))
    for y in range(size):
        t = y / max(size - 1, 1)
        column.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)))
    return column.resize((size, size))


def render(size, *, small=None, back=True, inset=0.0, ink=(INK_TOP, INK_BOTTOM)):
    small = size <= 32 if small is None else small
    over = max(4, 2048 // size)
    big = size * over
    scale = big / SIDE * (1 - 2 * inset)
    move = big * inset
    image = Image.new("RGBA", (big, big))
    if back:
        plate = Image.new("L", (big, big))
        radius = (200 if small else 228) * scale
        edge = big - move
        ImageDraw.Draw(plate).rounded_rectangle((move, move, edge - 1, edge - 1), radius, 255)
        image.paste(ramp(big, BACK_TOP, BACK_BOTTOM), mask=plate)
    mark = Image.new("L", (big, big))
    draw = ImageDraw.Draw(mark)
    for shape in shapes(small):
        draw.polygon([(x * scale + move, y * scale + move) for x, y in shape], fill=255)
    image.paste(ramp(big, *ink), mask=mark)
    return image.resize((size, size), Image.Resampling.BOX)


def svg(*, small=False, back=True, inset=0.0, ink=(INK_TOP, INK_BOTTOM)):
    color = lambda c: "#%02X%02X%02X" % c
    lines = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIDE} {SIDE}">', "  <defs>"]
    for name, (top, bottom) in {"ink": ink, "back": (BACK_TOP, BACK_BOTTOM)}.items():
        lines += [
            f'    <linearGradient id="{name}" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="{SIDE}">',
            f'      <stop offset="0" stop-color="{color(top)}"/>',
            f'      <stop offset="1" stop-color="{color(bottom)}"/>',
            "    </linearGradient>",
        ]
    move = SIDE * inset
    lines += ["  </defs>", f'  <g transform="translate({move:g} {move:g}) scale({1 - 2 * inset:g})">']
    if back:
        radius = 200 if small else 228
        lines.append(f'    <rect width="{SIDE}" height="{SIDE}" rx="{radius}" fill="url(#back)"/>')
    for shape in shapes(small):
        points = " ".join(f"{x:g},{y:g}" for x, y in shape)
        lines.append(f'    <polygon points="{points}" fill="url(#ink)"/>')
    return "\n".join(lines + ["  </g>", "</svg>", ""])


def save(image, name):
    path = OUT / name
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, optimize=True)


def write(text, name):
    path = OUT / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def main():
    dark_ink = ((0x5C, 0xA8, 0x08), (0x3E, 0x7C, 0x04))
    write(svg(), "svg/frametane.svg")
    write(svg(small=True), "svg/frametane-small.svg")
    write(svg(inset=0.1), "svg/frametane-macos.svg")
    write(svg(back=False), "svg/frametane-mark-dark-bg.svg")
    write(svg(back=False, ink=dark_ink), "svg/frametane-mark-light-bg.svg")
    save(render(1024, back=False), "png/frametane-mark-dark-bg-1024.png")
    save(render(1024, back=False, ink=dark_ink), "png/frametane-mark-light-bg-1024.png")
    for size in (16, 24, 32, 48, 64, 128, 256, 512, 1024):
        save(render(size), f"png/frametane-{size}.png")
    for size in (16, 24, 32, 48, 64, 128, 256, 512):
        save(render(size), f"linux/hicolor/{size}x{size}/apps/frametane.png")
    write(svg(), "linux/hicolor/scalable/apps/frametane.svg")

    # The sizes of the title bar, taskbar, Alt+Tab, desktop and Explorer at
    # the scalings Windows has, each drawn for itself.
    sizes = (16, 20, 24, 28, 32, 40, 48, 56, 64, 72, 80, 96, 128, 256)
    icons = [render(size, small=size <= 40) for size in sizes]
    path = OUT / "windows" / "frametane.ico"
    icons[-1].save(path, sizes=[(s, s) for s in sizes], append_images=icons[:-1])

    mac = render(1024, inset=0.1)
    save(mac, "macos/frametane-macos-1024.png")
    mac.save(OUT / "macos" / "frametane.icns")

    write(svg(small=True), "web/favicon.svg")
    web = [render(size, small=True) for size in (16, 32, 48)]
    web[-1].save(OUT / "web" / "favicon.ico", sizes=[(16, 16), (32, 32), (48, 48)], append_images=web[:-1])
    save(render(180), "web/apple-touch-icon.png")
    save(render(192), "web/icon-192.png")
    save(render(512), "web/icon-512.png")


if __name__ == "__main__":
    main()
