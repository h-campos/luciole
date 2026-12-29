"""Refait le film, la bannière, le bouton et l'image de partage dans assets/ :
  python outils/film.py            (demande ffmpeg et Pillow, environ deux minutes)
  python outils/film.py affiches   (tout sauf le film)
"""
import os
import subprocess
import sys
from PIL import Image


def draw(test, **settings):
    subprocess.run(["cargo", "test", "--release", "--", "--ignored", test], check=True, env={**os.environ, **settings})


def convert(source, *options):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", source, *options], check=True)


def picture(name):
    head, data = open(f"target/{name}.pam", "rb").read().split(b"ENDHDR\n", 1)
    size = dict(line.split() for line in head.decode().splitlines()[1:])
    return Image.frombytes("RGBA", (int(size["WIDTH"]), int(size["HEIGHT"])), data)


draw("film::affiches")
picture("banniere").save("assets/banner.webp", lossless=True, method=6)
picture("bouton").save("assets/download.webp", lossless=True, method=6)
# À poser à la main dans les réglages du dépôt, « Social preview » : GitHub n'a pas d'autre moyen.
picture("partage").convert("RGB").quantize(128, dither=Image.Dither.NONE).save("assets/social.png", optimize=True)
if "affiches" not in sys.argv:
    draw("film::film")
    convert("target/film.mp4", "-c:v", "libx264", "-preset", "veryslow", "-tune", "animation", "-crf", "24", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "assets/film.mp4")
    # La notice montre une image animée, car GitHub n'y lit pas les films : deux fois plus petite, et sans mouvement de fond.
    draw("film::film", TAILLE="0.5", DERIVE="0", SORTIE="target/petit.mp4")
    convert("target/petit.mp4", "-vf", "fps=20", "-c:v", "libwebp_anim", "-lossless", "0", "-q:v", "60", "-loop", "0", "assets/film.webp")
for file in os.scandir("assets"):
    if file.name.startswith(("banner", "download", "social", "film")):
        print(file.name, file.stat().st_size // 1024, "Ko")
