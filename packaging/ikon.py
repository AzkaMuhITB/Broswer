"""Menggambar ikon Broswer. Jalankan ulang hanya bila gambarnya diubah."""
import pathlib

from PIL import Image, ImageDraw

HERE = pathlib.Path(__file__).parent
N = 1024
BOLT = [(590, 130), (270, 570), (480, 570), (410, 894), (754, 430), (535, 430)]

mask = Image.new("L", (N, N), 0)
ImageDraw.Draw(mask).rounded_rectangle((32, 32, N - 32, N - 32), radius=230, fill=255)
shade = Image.linear_gradient("L").resize((N, N))
base = Image.composite(Image.new("RGB", (N, N), "#d9480f"), Image.new("RGB", (N, N), "#ff922b"), shade)
ImageDraw.Draw(base).polygon(BOLT, fill="white")
icon = base.convert("RGBA")
icon.putalpha(mask)

# BMP: tidak semua bagian Windows menggambar ikon kecil berformat PNG.
icon.save(HERE / "broswer.ico", bitmap_format="bmp", sizes=[(s, s) for s in (16, 20, 24, 32, 48, 64, 128, 256)])
for size in (32, 128):
    icon.resize((size, size), Image.LANCZOS).save(HERE.parent / "companion" / f"ikon{size}.png", optimize=True)
