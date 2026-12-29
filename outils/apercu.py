"""Refait assets/apercu.webp, l'image de la notice, avec de fausses données :
  ECHELLE=200 cargo test -- --ignored echelle   puis   python outils/apercu.py   (demande Pillow)
"""
import os
from PIL import Image

W, H = 2080, 1716
RAMP = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]


def picture(name):
    head, data = open(f"target/{name}-en.pam", "rb").read().split(b"ENDHDR\n", 1)
    size = dict(line.split() for line in head.decode().splitlines()[1:])
    return Image.frombytes("RGBA", (int(size["WIDTH"]), int(size["HEIGHT"])), data)


small = Image.new("RGB", (W // 4, H // 4), "#c9d3de")
for y in range(H // 4):
    for x in range(W // 4):
        if RAMP[y % 4][x % 4] < (x * 4 / W * 0.45 + y * 4 / H * 0.75) * 16:
            small.putpixel((x, y), (150, 170, 194))
image = small.resize((W, H), Image.NEAREST)
for name, x, y in [("accueil-0", 270, (H - 1120) // 2), ("musique", 1420, 40), ("horloge", 1420, 364), ("meteo2", 1744, 364), ("agenda-deux", 1420, 688),
                   ("notifs-deux", 1420, 1012), ("github", 1420, 1336), ("ia-une", 1744, 1336)]:
    card = picture(name)
    image.paste(card, (x, y), card)
image.resize((W * 3 // 4, H * 3 // 4), Image.LANCZOS).save("assets/apercu.webp", lossless=True, method=6)
print(os.path.getsize("assets/apercu.webp") // 1024, "Ko")
