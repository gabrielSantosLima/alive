from PIL import Image, ImageDraw, ImageFilter
import os

S = 2048  # supersampled
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

# Rounded square background with a subtle vertical gradient
bg = Image.new("RGBA", (S, S), (0, 0, 0, 0))
grad = Image.new("RGBA", (1, S))
for y in range(S):
    t = y / (S - 1)
    r = int(24 + (14 - 24) * t)
    g = int(24 + (14 - 24) * t)
    b = int(31 + (19 - 31) * t)
    grad.putpixel((0, y), (r, g, b, 255))
grad = grad.resize((S, S))

mask = Image.new("L", (S, S), 0)
md = ImageDraw.Draw(mask)
pad = int(S * 0.055)
md.rounded_rectangle([pad, pad, S - pad, S - pad], radius=int(S * 0.215), fill=255)
bg = Image.composite(grad, bg, mask)
img = Image.alpha_composite(img, bg)
d = ImageDraw.Draw(img)

# Hairline inner border
d.rounded_rectangle(
    [pad, pad, S - pad, S - pad],
    radius=int(S * 0.215),
    outline=(255, 255, 255, 26),
    width=int(S * 0.006),
)

# Screen outline (16:9)
m = int(S * 0.205)
top = int(S * 0.335)
bottom = int(S * 0.665)
d.rounded_rectangle(
    [m, top, S - m, bottom],
    radius=int(S * 0.07),
    outline=(243, 243, 246, 245),
    width=int(S * 0.026),
)

# Record dot with a soft coral glow
glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
gd = ImageDraw.Draw(glow)
cx, cy, r = S // 2, S // 2, int(S * 0.088)
gd.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(255, 71, 87, 165))
glow = glow.filter(ImageFilter.GaussianBlur(int(S * 0.045)))
img = Image.alpha_composite(img, glow)
d = ImageDraw.Draw(img)

d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(255, 71, 87, 255))
# small highlight for depth
hr = int(r * 0.26)
d.ellipse([cx - int(r * 0.38) - hr, cy - int(r * 0.38) - hr,
           cx - int(r * 0.38) + hr, cy - int(r * 0.38) + hr], fill=(255, 255, 255, 45))

os.makedirs("assets", exist_ok=True)
img = img.resize((1024, 1024), Image.LANCZOS)
img.save("assets/logo.png")

sizes = [16, 24, 32, 48, 64, 128, 256]
img.save("assets/logo.ico", sizes=[(s, s) for s in sizes])
print("ok")
