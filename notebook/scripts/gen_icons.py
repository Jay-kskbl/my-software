"""生成 Tauri 需要的应用图标（只用 Python 标准库，不需要安装任何东西）。

徽标按 plan-v1.3 §5.3.4：月牙 + 三叶草尖（夜野配色：象牙月牙 + 草青草叶，深蓝夜底）。
输出到 src-tauri/icons/：32x32.png、128x128.png、128x128@2x.png、icon.png、icon.ico（16/24/32/48 为 BMP 条目，256 为 PNG 条目）。

用法（notebook 目录下）：python3 scripts/gen_icons.py
"""

import math
import struct
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"

BG = (12, 20, 38)        # --bg-1 #0C1426
BG_EDGE = (30, 45, 82)   # --card-3 #1E2D52
MOON = (243, 233, 198)   # --logo-moon #F3E9C6
GRASS = (141, 195, 138)  # --logo-grass #8DC38A


def coverage(size: int, x: float, y: float):
    """返回该点 (r, g, b, a)，坐标已归一化到 [0, 1]。"""
    cx, cy = 0.5, 0.5
    # 圆角方形底（半径 0.22）
    r = 0.22
    dx = max(abs(x - cx) - (0.5 - r), 0.0)
    dy = max(abs(y - cy) - (0.5 - r), 0.0)
    if dx * dx + dy * dy > r * r:
        return None
    color = BG
    # 底部一抹地平线光
    if y > 0.70:
        t = min((y - 0.70) / 0.30, 1.0)
        color = tuple(int(BG[i] + (BG_EDGE[i] - BG[i]) * t) for i in range(3))
    # 月牙：大圆减去偏移的小圆
    mx, my, mr = 0.44, 0.40, 0.25
    sx, sy, sr = 0.55, 0.33, 0.22
    in_moon = (x - mx) ** 2 + (y - my) ** 2 <= mr * mr and (x - sx) ** 2 + (y - sy) ** 2 > sr * sr
    if in_moon:
        color = MOON
    # 三片草叶：从底部中心向上的细长叶片
    for base_x, lean, height in ((0.50, 0.00, 0.30), (0.42, -0.10, 0.22), (0.58, 0.10, 0.22)):
        y0 = 0.86
        t = (y0 - y) / height
        if 0.0 <= t <= 1.0:
            center = base_x + lean * t * t
            half = 0.045 * (1.0 - t) ** 0.8
            if abs(x - center) <= half:
                color = GRASS
    return color + (255,)


def render(size: int):
    ss = 4  # 超采样抗锯齿
    rows = []
    for py in range(size):
        row = []
        for px in range(size):
            acc = [0, 0, 0, 0]
            for sy in range(ss):
                for sx in range(ss):
                    c = coverage(size, (px + (sx + 0.5) / ss) / size, (py + (sy + 0.5) / ss) / size)
                    if c:
                        for i in range(3):
                            acc[i] += c[i]
                        acc[3] += 255
            n = ss * ss
            a = acc[3] // n
            if a:
                rgb = [int(acc[i] / (acc[3] / 255)) for i in range(3)]
            else:
                rgb = [0, 0, 0]
            row.append((min(rgb[0], 255), min(rgb[1], 255), min(rgb[2], 255), a))
        rows.append(row)
    return rows


def png_bytes(rows) -> bytes:
    h, w = len(rows), len(rows[0])
    raw = b"".join(b"\x00" + b"".join(struct.pack("BBBB", *p) for p in row) for row in rows)

    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def bmp_entry(rows) -> bytes:
    """ICO 中的 32 位 DIB 条目：BITMAPINFOHEADER + 自下而上的 BGRA + 1 位 AND 掩码。"""
    h, w = len(rows), len(rows[0])
    header = struct.pack("<IiiHHIIiiII", 40, w, h * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b"".join(
        b"".join(struct.pack("BBBB", p[2], p[1], p[0], p[3]) for p in row) for row in reversed(rows)
    )
    mask_row_bytes = ((w + 31) // 32) * 4
    mask = b"\x00" * (mask_row_bytes * h)
    return header + pixels + mask


def ico_bytes(images) -> bytes:
    """images: [(size, data_bytes)]"""
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b""
    blobs = b""
    for size, data in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        blobs += data
        offset += len(data)
    return out + entries + blobs


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    cache = {}

    def get(size: int):
        if size not in cache:
            cache[size] = render(size)
        return cache[size]

    (OUT / "32x32.png").write_bytes(png_bytes(get(32)))
    (OUT / "128x128.png").write_bytes(png_bytes(get(128)))
    (OUT / "128x128@2x.png").write_bytes(png_bytes(get(256)))
    (OUT / "icon.png").write_bytes(png_bytes(get(256)))
    ico = ico_bytes([(s, bmp_entry(get(s))) for s in (16, 24, 32, 48)] + [(256, png_bytes(get(256)))])
    (OUT / "icon.ico").write_bytes(ico)
    print("icons written to", OUT)


if __name__ == "__main__":
    main()
