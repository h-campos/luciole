"""Refait assets/apercu.webp, l'image de la notice, avec de fausses données :
  ECHELLE=200 cargo test -- --ignored echelle   puis   python outils/apercu.py   (demande Pillow)
"""
import os
from PIL import Image

W, H = 2160, 1184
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
# Trois colonnes de cartes ; une carte étroite prend une demi-colonne.
for name, column, row in [("musique", 0, 0), ("horloge", 1, 0), ("meteo2", 1.5, 0), ("agenda-deux", 2, 0),
                          ("notifs-deux", 0, 1), ("pomodoro-une", 1, 1), ("pc-une", 1.5, 1), ("taches-deux", 2, 1),
                          ("github", 0, 2), ("ia-une", 0.5, 2), ("annee-deux", 1, 2), ("batteries-deux", 2, 2)]:
    x, y = 122 + int(column * 648), 120 + row * 324
    card = picture(name)
    image.paste(card, (x, y), card)
image.resize((W * 3 // 4, H * 3 // 4), Image.LANCZOS).save("assets/apercu.webp", lossless=True, method=6)
print(os.path.getsize("assets/apercu.webp") // 1024, "Ko")
