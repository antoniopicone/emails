# Rewrites design/icon.svg (the app icon) and, with a second path, the tray icon:
#   python3 design/make_icon.py design/icon.svg tray.svg
# then `pnpm tauri icon` on a 1024 px rendering makes every size in src-tauri/icons.
# Draws the app icon: an isometric mailbox, white on the app's blue, on a 512 grid.
import math, sys
C, S = math.cos(math.radians(30)), math.sin(math.radians(30))
W, H, R, DEPTH = 120, 150, 60, 210          # front arch: width, height, top radius; body depth
OX, OY = 112, 236                            # where the front arch's top-left (local 0,0) lands

def front(x, y):                             # local front-face point -> canvas (left face of an isometric box)
    return (OX + x * C, OY + y + x * S)
def back(x, y):                              # the same point at the back of the box
    fx, fy = front(x, y)
    return (fx + DEPTH * C, fy - DEPTH * S)
def side(u, v):                              # a point on the right side: u along the depth, v down from the top
    fx, fy = front(W, v)
    return (fx + u * C, fy - u * S)

def arch(inset=0.0, n=40):                   # outline of the front arch, optionally inset
    pts = [(inset, H - inset)]
    for i in range(n + 1):
        a = math.pi - math.pi * i / n
        pts.append((R + (R - inset) * math.cos(a), R - (R - inset) * math.sin(a)))
    pts.append((W - inset, H - inset))
    return pts

def hull(points):
    pts = sorted(set((round(x, 2), round(y, 2)) for x, y in points))
    def cross(o, a, b): return (a[0]-o[0])*(b[1]-o[1]) - (a[1]-o[1])*(b[0]-o[0])
    lo, up = [], []
    for p in pts:
        while len(lo) >= 2 and cross(lo[-2], lo[-1], p) <= 0: lo.pop()
        lo.append(p)
    for p in reversed(pts):
        while len(up) >= 2 and cross(up[-2], up[-1], p) <= 0: up.pop()
        up.append(p)
    return lo[:-1] + up[:-1]

def path(points):
    return "M" + " L".join(f"{x:.1f} {y:.1f}" for x, y in points) + " Z"

blue, pale, white = "#256EF3", "#D3E2FD", "#FFFFFF"
outline = arch()
body = hull([front(*p) for p in outline] + [back(*p) for p in outline])
door = [front(*p) for p in arch(inset=16)]
slot_outer = [front(x, y) for x, y in [(34, 78), (86, 78), (86, 102), (34, 102)]]
slot_inner = [front(x, y) for x, y in [(42, 85), (78, 85), (78, 95), (42, 95)]]
# The flag: a bar along the side with its end raised, cut out of the body in the background blue.
flag = [side(u, v) for u, v in [(56, 92), (150, 92), (150, 40), (176, 40), (176, 116), (56, 116)]]
# The post, under the middle of the box, ending in a rounded foot.
cx, cy = front(W / 2, H)
cx, cy = cx + DEPTH / 2 * C, cy - DEPTH / 2 * S
post = f"M{cx-20:.1f} {cy-30:.1f} H{cx+20:.1f} V{cy+92:.1f} a20 20 0 0 1 -40 0 Z"

svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <rect width="512" height="512" rx="112" fill="{blue}"/>
  <g transform="translate(256 256) scale(0.86) translate(-255 -315)">
  <path d="{post}" fill="{white}"/>
  <path d="{path(body)}" fill="{white}" stroke="{white}" stroke-width="10" stroke-linejoin="round"/>
  <path d="{path(door)}" fill="{pale}" stroke="{blue}" stroke-width="8" stroke-linejoin="round"/>
  <path d="{path(slot_outer)}" fill="{blue}" stroke="{blue}" stroke-width="6" stroke-linejoin="round"/>
  <path d="{path(slot_inner)}" fill="{pale}"/>
  <path d="{path(flag)}" fill="{blue}" stroke="{blue}" stroke-width="4" stroke-linejoin="round"/>
  </g>
</svg>
'''
open(sys.argv[1], "w").write(svg)
if len(sys.argv) > 2:
    tray = svg.replace(f'<rect width="512" height="512" rx="112" fill="{blue}"/>', "")
    tray = tray.replace("scale(0.86)", "scale(1.42)")
    tray = tray.replace(f'fill="{white}" stroke="{white}"', f'fill="{blue}" stroke="{blue}"').replace(f'd="{post}" fill="{white}"', f'd="{post}" fill="{blue}"')
    tray = tray.replace(f'd="{path(door)}" fill="{pale}" stroke="{blue}"', f'd="{path(door)}" fill="{pale}" stroke="{pale}"')
    tray = tray.replace(f'fill="{blue}" stroke="{blue}" stroke-width="6"', f'fill="{white}" stroke="{white}" stroke-width="6"')
    tray = tray.replace(f'd="{path(flag)}" fill="{blue}" stroke="{blue}"', f'd="{path(flag)}" fill="{white}" stroke="{white}"')
    open(sys.argv[2], "w").write(tray)
xs = [p[0] for p in body]; ys = [p[1] for p in body]
print("body x", min(xs), max(xs), "y", min(ys), max(ys), "post foot", cy + 112)
