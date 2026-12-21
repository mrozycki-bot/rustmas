#!/usr/bin/env python3
"""Generates the picture fixtures in light-detection/tests/fixtures/pictures/ with OpenCV.

Everything under "expected" is what cv2 itself computes, following the old configurator
(`cv.rs`): `imread(path, 1)`, `BGR2GRAY`, `absdiff`, one default `erode`, `minMaxLoc`.

Of the `detection` cases, the tests still compare the grayscale pictures, and for scenes with a light
its position. The difference and erosion are what the old configurator computed.

Run from the repository root (the fixtures in the repository were made with OpenCV 5.1.0):

    python3 -I light-detection/tests/fixtures/generate_pictures.py

Needs cv2 and numpy. The random seeds are fixed. Files written:

- detection/<case>_off.png, <case>_on.png: a lossless pair, or .jpg for the `jpeg_*` cases.
- detection/<case>_expected.png: grayscale off, grayscale on, difference and eroded difference,
  stacked from top to bottom.
- detection/maxima.txt: `case x y value` from minMaxLoc on the eroded difference.
- decode/<case>.png or .jpg, and decode/<case>_expected.png: what cv2.imread(path, 1) returns.
- invalid/*: pictures that must be refused (too large, or incomplete).
- limit/*: pictures just within the size limit.
- ring.png: the pixels that cv2.circle draws fully for a radius 20, thickness 2 ring.
"""

import os
import shutil
import struct
import zlib

import cv2
import numpy as np

OUTPUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures")


def path(*parts):
    return os.path.join(OUTPUT, *parts)


def write_bytes(name, data):
    with open(name, "wb") as file:
        file.write(data)


def write_png(name, picture):
    assert cv2.imwrite(name, picture, [cv2.IMWRITE_PNG_COMPRESSION, 9]), name


def encode(extension, picture, params=()):
    ok, data = cv2.imencode(extension, picture, list(params))
    assert ok
    return data.tobytes()


# --- Handmade PNG and EXIF data, for the variants cv2 cannot write -----------------------------


def chunk(kind, data):
    checksum = zlib.crc32(kind + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", checksum)


def png(width, height, bit_depth, color_type, scanlines, extra=(), interlace=0):
    header = struct.pack(">IIBBBBB", width, height, bit_depth, color_type, 0, 0, interlace)
    raw = b"".join(b"\x00" + bytes(line) for line in scanlines)
    result = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
    for kind, data in extra:
        result += chunk(kind, data)
    return result + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def pack_bits(values, bit_depth):
    """One scanline of samples below 8 bits, most significant first."""
    line = bytearray((len(values) * bit_depth + 7) // 8)
    for i, value in enumerate(values):
        shift = 8 - bit_depth - (i * bit_depth) % 8
        line[i * bit_depth // 8] |= int(value) << shift
    return line


def adam7(picture):
    """Scanlines of an 8-bit RGB picture in Adam7 order."""
    passes = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
              (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    lines = []
    for x0, y0, dx, dy in passes:
        part = picture[y0::dy, x0::dx]
        if part.size:
            lines.extend(row.tobytes() for row in part)
    return lines


def exif(orientation, order="<"):
    """A TIFF block whose only entry is the orientation."""
    mark = b"II" if order == "<" else b"MM"
    return (mark + struct.pack(order + "HI", 42, 8) + struct.pack(order + "H", 1)
            + struct.pack(order + "HHIHH", 0x0112, 3, 1, orientation, 0)
            + struct.pack(order + "I", 0))


def jpeg_with_exif(jpeg, block):
    segment = b"Exif\x00\x00" + block
    return jpeg[:2] + b"\xff\xe1" + struct.pack(">H", len(segment) + 2) + segment + jpeg[2:]


# --- Detection -----------------------------------------------------------------------------------


def old_pipeline(off_file, on_file):
    """cv.rs, find_light_from_diff_with_output."""
    off = cv2.cvtColor(cv2.imread(off_file, 1), cv2.COLOR_BGR2GRAY)
    on = cv2.cvtColor(cv2.imread(on_file, 1), cv2.COLOR_BGR2GRAY)
    diff = cv2.absdiff(off, on)
    # The border value is left at its default, morphologyDefaultBorderValue(), as in cv.rs.
    eroded = cv2.erode(diff, None, anchor=(-1, -1), iterations=1,
                       borderType=cv2.BORDER_CONSTANT)
    _, value, _, location = cv2.minMaxLoc(eroded)
    return (off, on, diff, eroded), location, int(value)


def black(width, height):
    return np.zeros((height, width, 3), np.uint8)


def noise(rng, width, height, low=0, high=256):
    return rng.integers(low, high, (height, width, 3), np.uint8)


def with_blocks(width, height, blocks):
    """A black picture with gray rectangles (x, y, w, h, value)."""
    picture = black(width, height)
    for x, y, w, h, value in blocks:
        picture[y:y + h, x:x + w] = value
    return picture


def scene(rng, width, height, light):
    """Something like a dim room, and the same with a coloured light switched on."""
    ramp = np.linspace(10, 90, width)[None, :, None] + np.linspace(0, 40, height)[:, None, None]
    room = np.repeat(ramp, 3, axis=2)
    off = np.clip(room + rng.normal(0, 3, room.shape), 0, 255).astype(np.uint8)
    on = np.clip(room + rng.normal(0, 3, room.shape), 0, 255).astype(np.uint8)
    cv2.circle(on, light, 3, (230, 250, 240), -1, cv2.LINE_AA)
    return off, on


def detection_cases():
    rng = np.random.default_rng(1203)
    cases = {}
    cases["noise"] = (noise(rng, 61, 47), noise(rng, 61, 47))
    cases["noise_wide"] = (noise(rng, 131, 19), noise(rng, 131, 19))
    cases["noise_dim"] = (noise(rng, 33, 31, 0, 12), noise(rng, 33, 31, 0, 12))
    cases["scene"] = scene(rng, 64, 48, (41, 17))
    same = noise(rng, 40, 30)
    cases["identical"] = (same, same.copy())
    cases["all_black"] = (black(20, 10), black(20, 10))
    # Equal maxima. The first one row by row wins, even when a later row has a smaller x.
    cases["ties_rows"] = (black(64, 20), with_blocks(
        64, 20, [(40, 3, 3, 3, 200), (2, 9, 3, 3, 200), (55, 9, 3, 3, 200)]))
    cases["ties_same_row"] = (black(64, 12), with_blocks(
        64, 12, [(50, 4, 3, 3, 150), (11, 4, 3, 3, 150), (30, 5, 3, 3, 150)]))
    cases["ties_darker"] = (with_blocks(30, 12, [(3, 2, 3, 3, 180), (20, 6, 3, 3, 180)]),
                            black(30, 12))
    cases["ties_flat"] = (black(9, 7), np.full((7, 9, 3), 255, np.uint8))
    # Peaks in the corners and along the borders, where the neighbourhood is cut off.
    corners = {"top_left": (0, 0), "top_right": (14, 0),
               "bottom_left": (0, 10), "bottom_right": (14, 10)}
    for name, (x, y) in corners.items():
        cases["corner_" + name] = (black(16, 12), with_blocks(
            16, 12, [(x, y, 2, 2, 220), (6, 5, 3, 3, 90)]))
    borders = {"top": (6, 0, 3, 2), "bottom": (6, 10, 3, 2),
               "left": (0, 4, 2, 3), "right": (14, 4, 2, 3)}
    for name, (x, y, w, h) in borders.items():
        cases["border_" + name] = (black(16, 12), with_blocks(16, 12, [(x, y, w, h, 210)]))
    # Erosion removes single pixels and thin lines.
    cases["isolated_pixel"] = (black(32, 24), with_blocks(
        32, 24, [(5, 5, 1, 1, 255), (20, 14, 3, 3, 100)]))
    cases["only_noise_removed"] = (black(32, 24), with_blocks(
        32, 24, [(0, 0, 1, 1, 255), (31, 23, 1, 1, 255), (10, 0, 1, 24, 250), (0, 12, 32, 1, 250)]))
    # On either side of the confidence threshold of 0.3.
    cases["just_confident"] = (black(12, 10), with_blocks(12, 10, [(4, 3, 3, 3, 77)]))
    cases["just_unconfident"] = (black(12, 10), with_blocks(12, 10, [(4, 3, 3, 3, 76)]))
    # Odd and tiny sizes.
    for width, height in [(1, 1), (1, 2), (2, 1), (1, 17), (17, 1), (2, 2), (3, 3), (2, 7),
                          (7, 2), (5, 5)]:
        cases[f"size_{width}x{height}"] = (noise(rng, width, height), noise(rng, width, height))
    cases["size_1x9_block"] = (black(1, 9), with_blocks(1, 9, [(0, 5, 1, 3, 130)]))
    cases["size_9x1_block"] = (black(9, 1), with_blocks(9, 1, [(6, 0, 3, 1, 140)]))
    # JPEG pairs. The decoders differ slightly, so these are compared with a tolerance.
    cases["jpeg_scene"] = scene(rng, 96, 64, (23, 50))
    cases["jpeg_scene_odd"] = scene(rng, 75, 53, (70, 4))
    return cases


def write_detection():
    maxima = []
    for name, (off, on) in detection_cases().items():
        extension = ".jpg" if name.startswith("jpeg_") else ".png"
        off_file = path("detection", name + "_off" + extension)
        on_file = path("detection", name + "_on" + extension)
        for file, picture in [(off_file, off), (on_file, on)]:
            params = [cv2.IMWRITE_JPEG_QUALITY, 95] if extension == ".jpg" else []
            write_bytes(file, encode(extension, picture, params))
        stages, (x, y), value = old_pipeline(off_file, on_file)
        write_png(path("detection", name + "_expected.png"), np.vstack(stages))
        maxima.append(f"{name} {x} {y} {value}")
    write_bytes(path("detection", "maxima.txt"), ("\n".join(maxima) + "\n").encode())


# --- Decoding ------------------------------------------------------------------------------------


def marked_picture():
    """Different in every corner, so that every orientation looks different."""
    picture = np.zeros((16, 24, 3), np.uint8)
    picture[:8, :12] = (220, 40, 30)
    picture[:8, 12:] = (40, 200, 60)
    picture[8:, :12] = (30, 60, 210)
    picture[8:, 12:] = (230, 220, 200)
    picture[2:5, 2:9] = (255, 255, 255)
    return picture[:15, :23]


def decode_cases():
    rng = np.random.default_rng(77)
    files = {}
    w, h = 13, 11

    def samples(channels, top=256, dtype=np.uint8):
        return rng.integers(0, top, (h, w, channels), dtype)

    def lines(array):
        return [row.tobytes() for row in array]

    def lines16(array):
        return [row.astype(">u2").tobytes() for row in array]

    def low_depth(depth):
        return [pack_bits(row, depth) for row in rng.integers(0, 1 << depth, (h, w))]

    palette = rng.integers(0, 256, 16 * 3, np.uint8).tobytes()

    files["rgb8.png"] = encode(".png", samples(3))
    files["rgba8.png"] = encode(".png", samples(4))
    files["gray8.png"] = encode(".png", samples(1))
    files["gray_alpha8.png"] = png(w, h, 8, 4, lines(samples(2)))
    for depth in (1, 2, 4):
        files[f"gray{depth}.png"] = png(w, h, depth, 0, low_depth(depth))
    files["palette8.png"] = png(w, h, 8, 3, lines(samples(1, 16)), [(b"PLTE", palette)])
    files["palette4.png"] = png(w, h, 4, 3, low_depth(4), [(b"PLTE", palette)])
    files["palette1.png"] = png(w, h, 1, 3, low_depth(1), [(b"PLTE", palette[:6])])
    files["palette_alpha.png"] = png(w, h, 8, 3, lines(samples(1, 16)),
                                     [(b"PLTE", palette), (b"tRNS", bytes(range(0, 256, 17)))])
    keyed = samples(3)
    keyed[0, 0] = (1, 2, 3)
    files["rgb_transparent_color.png"] = png(
        w, h, 8, 2, lines(keyed), [(b"tRNS", struct.pack(">HHH", 1, 2, 3))])
    keyed = samples(1)
    keyed[0, 0] = 9
    files["gray_transparent_color.png"] = png(
        w, h, 8, 0, lines(keyed), [(b"tRNS", struct.pack(">H", 9))])
    # 16 bits per sample, including values where rounding and truncating differ.
    edges = np.array([0, 127, 128, 255, 256, 383, 384, 511, 65280, 65407, 65408, 65535, 4863],
                     np.uint16)
    for name, color_type, channels in [("gray16", 0, 1), ("gray_alpha16", 4, 2),
                                       ("rgb16", 2, 3), ("rgba16", 6, 4)]:
        picture = samples(channels, 65536, np.uint16)
        picture[0] = edges[:, None]
        files[name + ".png"] = png(w, h, 16, color_type, lines16(picture))
    files["interlaced.png"] = png(w, h, 8, 2, adam7(samples(3)), interlace=1)
    files["gamma_chunk.png"] = png(w, h, 8, 2, lines(samples(3)),
                                   [(b"gAMA", struct.pack(">I", 100000))])

    # JPEG: a smooth picture with a bright spot and a little noise, and raw noise as the worst
    # case for differences in chroma upsampling.
    smooth, lit = scene(rng, 49, 35, (30, 12))
    smooth[:, :, 0] = lit[:, :, 0]
    smooth[5:15, 5:20] = (20, 40, 220)
    quality = [cv2.IMWRITE_JPEG_QUALITY, 95]
    sampling = cv2.IMWRITE_JPEG_SAMPLING_FACTOR
    files["jpeg_420.jpg"] = encode(".jpg", smooth, quality)
    files["jpeg_422.jpg"] = encode(".jpg", smooth, quality + [sampling, cv2.IMWRITE_JPEG_SAMPLING_FACTOR_422])
    files["jpeg_444.jpg"] = encode(".jpg", smooth, quality + [sampling, cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444])
    files["jpeg_gray.jpg"] = encode(".jpg", smooth[:, :, 1], quality)
    files["jpeg_progressive.jpg"] = encode(".jpg", smooth, quality + [cv2.IMWRITE_JPEG_PROGRESSIVE, 1])
    files["jpeg_restart.jpg"] = encode(".jpg", smooth, quality + [cv2.IMWRITE_JPEG_RST_INTERVAL, 1])
    files["jpeg_noise.jpg"] = encode(".jpg", noise(rng, 41, 37), quality)

    # The eight EXIF orientations, lossless and lossy. Orientation 6 also in big-endian order.
    marked = marked_picture()
    marked_png = png(23, 15, 8, 2, lines(marked[:, :, ::-1].copy()))
    marked_jpeg = encode(".jpg", marked, quality)
    # An eXIf chunk goes between IHDR (ends at byte 33) and the pixel data.
    for orientation in range(1, 9):
        files[f"orientation{orientation}.png"] = (
            marked_png[:33] + chunk(b"eXIf", exif(orientation)) + marked_png[33:])
        files[f"orientation{orientation}.jpg"] = jpeg_with_exif(marked_jpeg, exif(orientation))
    files["orientation6_big_endian.jpg"] = jpeg_with_exif(marked_jpeg, exif(6, ">"))
    return files


def write_decoding():
    for name, data in decode_cases().items():
        file = path("decode", name)
        write_bytes(file, data)
        expected = cv2.imread(file, 1)
        assert expected is not None, name
        stem, extension = name.split(".")
        write_png(path("decode", f"{stem}_{extension}_expected.png"), expected)


# --- Size limits and damaged data ----------------------------------------------------------------


def write_limits():
    quality = [cv2.IMWRITE_JPEG_QUALITY, 95]
    for extension in (".png", ".jpg"):
        for width, height in [(4096, 1), (1, 4096)]:
            write_bytes(path("limit", f"{width}x{height}{extension}"),
                        encode(extension, black(width, height), quality if extension == ".jpg" else []))
        for width, height in [(4097, 1), (1, 4097)]:
            write_bytes(path("invalid", f"too_large_{width}x{height}{extension}"),
                        encode(extension, black(width, height), quality if extension == ".jpg" else []))
    # Headers that claim a huge picture, followed by no pixel data at all.
    header = struct.pack(">IIBBBBB", 100000, 100000, 8, 2, 0, 0, 0)
    write_bytes(path("invalid", "too_large_100000x100000.png"),
                b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header))
    jpeg = bytearray(encode(".jpg", black(8, 8), quality))
    frame = jpeg.index(b"\xff\xc0")
    jpeg[frame + 5:frame + 9] = struct.pack(">HH", 65535, 65535)
    scan = jpeg.index(b"\xff\xda")
    end = scan + 2 + struct.unpack(">H", jpeg[scan + 2:scan + 4])[0]
    write_bytes(path("invalid", "too_large_65535x65535.jpg"), bytes(jpeg[:end]))
    # Well-formed chunks, but only 3 of the 8 rows of pixels.
    write_bytes(path("invalid", "missing_rows.png"), png(8, 8, 8, 2, [bytes(24)] * 3))


def write_ring():
    canvas = np.zeros((64, 64), np.uint8)
    cv2.circle(canvas, (32, 32), 20, 255, 2, cv2.LINE_AA)
    write_png(path("ring.png"), np.where(canvas == 255, 255, 0).astype(np.uint8))


def main():
    shutil.rmtree(OUTPUT, ignore_errors=True)
    os.makedirs(path("detection"))
    os.makedirs(path("decode"))
    os.makedirs(path("limit"))
    os.makedirs(path("invalid"))
    write_detection()
    write_decoding()
    write_limits()
    write_ring()
    print("OpenCV", cv2.__version__)


if __name__ == "__main__":
    main()
