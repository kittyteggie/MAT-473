"""Casos diferenciales de images.py, chat/media.py y uwuframe.py. Ejecutar desde python-ref."""
import base64
import io
import json
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageSequence

sys.path.insert(0, str(Path.cwd()))
from tagbot import images, uwuframe
from tagbot.chat import media

DEST = Path("../crates/tagbot-imaging/tests/golden")
LABEL = "de Tenor 🎀"


def encoded(data):
    return base64.b64encode(data).decode()


def describe(data, compare=False):
    im = Image.open(io.BytesIO(data))
    result = dict(size=im.size, format=im.format, mode=im.mode, frames=getattr(im, "n_frames", 1),
                  loop=im.info.get("loop"), alpha=im.has_transparency_data,
                  bucket=sum(len(data) > n for n in (media.BIG_FILE, images.UPLOAD_BYTES, media.API_LIMIT)))
    if compare:
        # Muestreo en el centro de las celdas, sin interpolación de otra biblioteca.
        rgba = im.convert("RGBA")
        result["sample"] = encoded(bytes(c for y in range(21) for x in range(21)
                                         for c in rgba.getpixel(((2*x+1)*im.width//42,
                                                                 (2*y+1)*im.height//42))))
    if im.format == "GIF":
        result["durations"] = [f.info.get("duration", 0) for f in ImageSequence.Iterator(im)]
        result["disposals"] = [f.disposal_method for f in ImageSequence.Iterator(im)]
    return result


def run(data, *, compare=False, limit=10_000_000, pad=0, side=2560):
    item = dict(data=encoded(data), pad=pad, side=side, limit=limit)
    data = data.ljust(pad, b"\0")
    mime = media.sniff(data)
    pic = media.prepare(data, LABEL)
    item["chat"] = None
    if pic:
        kind, raw = pic.data_url.split(",")
        raw = base64.b64decode(raw)
        item["chat"] = dict(mime=kind[5:-7], note=pic.note, same=raw == data,
                            meta=describe(raw, compare and raw != data))
    original = images.SourceImage(data, mime, "mi.foto.bin")
    upload = images.shrink(original)
    item["upload"] = dict(mime=upload.mime, name=upload.name, same=upload is original)
    if upload is not original:
        item["upload"]["meta"] = describe(upload.data, compare)
    output = uwuframe.add_frame(data, limit, side=side)
    item["uwu"] = dict(ext=output[1], meta=describe(output[0], compare)) if output else None
    return item


def still(size, mode, fmt="PNG", orientation=1, opaque=False):
    im = Image.new("RGB", size, (110, 125, 193))
    draw = ImageDraw.Draw(im)
    w, h = size
    draw.rectangle((w//3, h//4, w, h), (239, 146, 155))
    draw.ellipse((0, 0, w//2, h//2), (45, 204, 93))
    im = im.convert(mode)
    if mode == "RGBA" and not opaque:
        im.putalpha(178)
    if mode == "P" and not opaque:
        im.info["transparency"] = im.getpixel((0, 0))
    out = io.BytesIO()
    opts = {}
    if orientation != 1:
        exif = Image.Exif()
        exif[274] = orientation
        opts["exif"] = exif
    im.save(out, fmt, **opts)
    return out.getvalue()


def animation(n, fmt="GIF", clear=False, disposal=1, long=False, size=(64, 48), poster=False):
    frames = []
    for i in range(n):
        im = Image.new("RGBA", size, (0, 0, 0, 0) if clear else (37, 59, 70, 255))
        draw = ImageDraw.Draw(im)
        x = (i * 11) % (size[0] // 2)
        draw.rectangle((x, 5, x + size[0]//2, size[1]-6),
                       ((i * 79) % 256, (i * 43) % 256, (i * 17) % 256, 255))
        frames.append(im)
    out = io.BytesIO()
    durations = [([140, 170, 210] if long else [0, 10, 30, 70, 100, 50])[i % (3 if long else 6)]
                 for i in range(n)]
    frames[0].save(out, fmt, append_images=frames[1:], save_all=True, loop=3,
                   duration=durations if n > 1 else 70, disposal=disposal, lossless=True, default_image=poster)
    return out.getvalue()


def matrix():
    for size in [(1, 1), (19, 31), (63, 63), (127, 23), (32, 250), (317, 239), (723, 736)]:
        for mode in ["RGB", "RGBA", "P", "L"]:
            yield run(still(size, mode), compare=size == (317, 239))
    for size in [(2048, 15), (2049, 17), (2576, 511), (2577, 511), (2599, 1733),
                 (1937, 1937), (1456, 2576), (1, 3001), (3000, 1), (8000, 6000)]:
        yield run(still(size, "RGB"), compare=True)
    for mode in ["RGB", "RGBA", "P", "L"]:
        for pad in [2_000_000, 2_000_001, 4*1024**2, 4*1024**2+1]:
            yield run(still((96, 82), mode), pad=pad)
        yield run(still((3023, 551), mode, opaque=True), pad=4_200_000, compare=True)
    for n in range(2, 9):
        yield run(still((120, 220), "RGB", "JPEG", n), pad=4_200_000, compare=True)
    for fmt in ["PNG", "WEBP"]:
        yield run(still((171, 256), "RGBA", fmt, 6), compare=True)
    for limit in [0, 200, 6500, 10_000_000]:
        yield run(still((512, 283), "RGB"), limit=limit, side=231)
    for n in [1, 2, 3, 4, 5, 8, 24, 25, 26, 31, 60, 151]:
        yield run(animation(n, long=n in [24, 25, 31, 151]), compare=n in [2, 5, 31])
    for clear in [True, False]:
        for disposal in [1, 2, 3]:
            yield run(animation(7, clear=clear, disposal=disposal), compare=True)
        for fmt in ["PNG", "WEBP"]:
            for n in [3, 27]:
                yield run(animation(n, fmt, clear, 0, True), compare=True)
    yield run(animation(6, "PNG", False, 0, True, poster=True), compare=True)
    yield run(animation(4, size=(623, 300)), compare=True)
    yield run(animation(12), limit=100)
    # Mucho lienzo pero pocas modificaciones: la animación excede el tope y solo se enmarca la portada.
    original = animation(100)
    yield run(original[:6] + b"\x00\x08\x00\x08" + original[10:])
    for size in [(503, 340), (310, 370)]:
        yield run(animation(3, "GIF", True, 2, True, size), compare=True)


def api_errors():
    for status in (400, 401, 403, 404, 422, 429, 500, 503):
        for detail in (None, {}, {"message": "Crédito"}, {"code": "content_policy_violation"},
                       {"code": "moderation_blocked"}, {"type": "insufficient_quota"},
                       {"type": "model_not_found"}, {"message": "The SAFETY SYSTEM."},
                       {"message": "Your organization MUST BE VERIFIED."},
                       {"message": "Billing"}, {"message": "Á🦊שלום" * 75}):
            body = {"error": detail}
            yield [status, body, str(images.OpenAIImages.error_for(status, body, "modelo ñ"))]


def settings():
    for name in ("IMAGE_QUALITY", "IMAGE_USER_LIMIT", "IMAGE_GUILD_LIMIT", "IMAGE_COOLDOWN"):
        for value in ("", " ", "low", " HIGH ", "Medium", "ultra", "0", "-1", "+100_000",
                      "100001", "-0", "2.5", "2,5", "٣", "5e1", "42_", "inf"):
            try:
                parsed = images.parse_settings({name: value})
                result = [parsed.quality, parsed.user_daily_limit, parsed.guild_daily_limit, parsed.cooldown]
            except ValueError as error:
                result = str(error)
            yield [name, value, result]


def main():
    headers = [b"", b"<html>", b"GIF88a", b"riff0000WEBP", b"RIFFWEBP", b"\xff\xd8",
               b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a", b"RIFF1234WEBP"]
    headers += [h[:i] + suffix for h in headers[:] for i in range(len(h)+1)
                for suffix in (b"", b"\0", b"\xff\x01xx")]
    rng = random.Random(17)
    headers += [rng.randbytes(i) for i in range(65)]
    headers = list(dict.fromkeys(headers))
    sizes = []
    for w, h in [(rng.randrange(1, 8001), rng.randrange(1, 6001)) for _ in range(300)] + [
            (5120, 3), (5120, 5), (2577, 2), (100, 5000), (8000, 6000)]:
        # La misma aritmética de thumbnail, sin asignar los píxeles de 300 fotos.
        im = Image.new("L", (1, 1))
        im._size = (w, h)
        im.resize = lambda size, *a, **kw: Image.new("L", size)
        media.fit(im)
        sizes.append([[w, h], im.size, uwuframe._fit((w, h), 2560)])
    cases = list(matrix())
    data = dict(errors=list(api_errors()), settings=list(settings()), images=cases, sizes=sizes, costs={q: images.estimate_cost(q) for q in images.QUALITIES},
                headers=[[encoded(h), images.sniff_image(h), images.is_gif(h), media.sniff(h)] for h in headers])
    (DEST / "imaging.json").write_text(json.dumps(data, ensure_ascii=False, indent=1)+"\n")
    print({k: len(v) for k, v in data.items()})


if __name__ == "__main__":
    main()
