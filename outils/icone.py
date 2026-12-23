"""Fabrique assets/icone.res, l'icône du programme en trois tailles. À relancer seulement pour changer le dessin."""
import io, os, struct
from PIL import Image, ImageDraw


def icone(n):
    """Trois points sur trois, dont un allumé, sur une carte noire ; dessinée 8 fois trop grande puis réduite."""
    k = n * 8 / 16; im = Image.new("RGBA", (n * 8, n * 8)); d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, n * 8 - 1, n * 8 - 1), 3.5 * k, "#0a0a0b", "#3a3a40", max(1, round(k * .6)))
    for i in range(9):
        x, y = (4 + i % 3 * 4) * k, (4 + i // 3 * 4) * k; r = (1.9 if i == 5 else 1.35) * k
        d.ellipse((x - r, y - r, x + r, y + r), "#ff4b2b" if i == 5 else ("#f4f4f5" if i in (0, 1, 3, 4) else "#8f8f96"))
    return im.resize((n, n), Image.LANCZOS)


def image(im):
    """Format DIB pour les petites tailles, PNG au-delà : le plus léger que Windows accepte partout."""
    if im.width >= 48:
        b = io.BytesIO(); im.save(b, "PNG", optimize=True); return b.getvalue()
    n = im.width; r, g, b, a = im.transpose(Image.FLIP_TOP_BOTTOM).split()
    return struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0) + Image.merge("RGBA", (b, g, r, a)).tobytes() + bytes((n + 31) // 32 * 4 * n)


pad = lambda b: b + bytes(-len(b) % 4)

def entree(genre, nom, donnees, langue=0x40C):
    return struct.pack("<IIHHHHIHHII", len(donnees), 32, 0xFFFF, genre, 0xFFFF, nom, 0, 0x1030 if genre else 0, langue if genre else 0, 0, 0) + pad(donnees)


tailles = [icone(n) for n in (16, 32, 48)]; images = [image(i) for i in tailles]
groupe = struct.pack("<HHH", 0, 1, len(images)) + b"".join(struct.pack("<BBBBHHIH", i.width, i.height, 0, 0, 1, 32, len(d), n + 1) for n, (i, d) in enumerate(zip(tailles, images)))
sortie = os.path.join(os.path.dirname(__file__), "..", "assets", "icone.res")
with open(sortie, "wb") as f:
    f.write(entree(0, 0, b"") + b"".join(entree(3, n + 1, d) for n, d in enumerate(images)) + entree(14, 1, groupe))
print(os.path.getsize(sortie), "octets")
