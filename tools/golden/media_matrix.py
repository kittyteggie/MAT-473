"""Diferenciales de media.py y ytpick.py. Ejecutar desde python-ref con el entorno de desarrollo."""
import asyncio
import dataclasses as dc
import json
import random
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from PIL import Image, ImageDraw

sys.path.insert(0, str(Path.cwd()))
from tagbot import media as m, ytpick as y, mediacmds
from tests import test_ytpick as yt

DEST = Path("../crates/tagbot-media/tests/golden")
MB = 1024**2
LIMIT = 10 * MB
ARGS = {
    "speed": ["", "0.25x", "1,5", "3.14159265", "4", "4.01", "nan", "0"],
    "trim": ["", "1.2345-3.7", "0 0", "2", "1:23 1:24", "0.1255 0.5", "ayer", "4:10:30"],
    "loop": ["", "2", "3.99", "20", "1", "21"],
    "volume": ["", "0", "10", "2x", "db", "-40dB", "40DB", "+1,5db", "41db", "inf"],
    "bassboost": ["", "1", "15", "40", "41"],
    "rotate": ["", "-90", "180", "0", "360", "45", "-12.1", "0.00001", "361"],
    "resize": ["", "512", "512x512", "50%", "2x", "100 × 117", "1*1", "4096x4096",
               "９０x３０", "0.5", "10", "10.01", "10000", "4097x1", "0x1"],
    "deepfry": ["", "0.5", "0.5625", "1.25", "3", "3.01"],
    "caption": ["", "hola", "¡Qué tal! 😂 café", "línea uno\nlínea dos"],
    "meme": [" | ", "arriba | abajo", "corazón ❤; ¿dónde?", "texto"],
    "magik": ["", "1", "2.0625", "10", "0.5"],
}
INFOS = [
    m.Info(Path("foto.png"), "image", 511, 317, size=5000, demuxer="png_pipe", vcodec="png"),
    m.Info(Path("anim.gif"), "gif", 161, 121, 2.6, 1000/37, 70, demuxer="gif", vcodec="gif"),
    m.Info(Path("anim-webp.gif"), "gif", 684, 382, 6.5, 25, 163, demuxer="gif", vcodec="gif"),
    m.Info(Path("test.mp4"), "video", 641, 359, 30, 30000/1001, 899, True, 44102, 8*MB,
           "mov,mp4,m4a,3gp,3g2,mj2", "mov", "h264", "aac", "yuv420p", 92),
    m.Info(Path("mudo.mkv"), "video", 1920, 1080, 95, 60, 5700, False, 48000, 108_000_000,
           "matroska,webm", "matroska", "hevc", "", "yuv420p10le"),
    m.Info(Path("audio.mp3"), "audio", duration=1.5, has_audio=True, demuxer="mp3", acodec="mp3"),
    m.Info(Path("largo.mp4"), "video", 1080, 1920, 1820.5, 30, 54615, True, 48000, 270*MB,
           "mov,mp4", "mov", "h264", "aac", "yuv420p", 128),
    m.Info(Path("tiny.mp4"), "video", 93, 89, 0, 0, 0, True, 22050, 525, vcodec="vp9"),
]


def dump(name, rows, work=None):
    # Una fila por caso para poder ver las diferencias en git.
    lines = [json.dumps(r, default=str, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
             for r in rows]
    raw = "[\n" + ",\n".join(lines) + "\n]\n"
    if work:
        raw = raw.replace(str(work), "@WORK@")
    (DEST / f"{name}.json").write_text(raw)
    print(name, len(rows))


async def pipeline(work):
    calls = []
    limit = LIMIT

    async def run(args, *, timeout=m.JOB_TIMEOUT, **_):
        calls.append([args, timeout])
        if args[0] == m.MAGICK:
            (work / "magick.pam").write_bytes(
                b"P7\nWIDTH 8\nHEIGHT 9\nDEPTH 3\nMAXVAL 255\nENDHDR\n" + bytes(216))
        elif args[-1] != "/dev/null":
            # Obligar a probar todas las calidades sin codificar nada.
            with Path(args[-1]).open("wb") as handle:
                handle.truncate(limit + 1)
        return ""

    rows = []
    with patch.object(m, "run", run):
        for info in INFOS:
            cases = [(name, arg, None) for name, effect in m.EFFECTS.items() if info.kind in effect.kinds
                     for arg in ARGS.get(name, [""])]
            cases += [("", "", fmt) for fmt in sorted(m.ALL_FORMATS)]
            if info.visual:
                cases += [("deepfry", "1", "png"), ("deepfry", "1", "jpg")]
            for name, arg, fmt in cases:
                calls.clear()
                row = dict(info=dc.asdict(info), name=name, arg=arg, fmt=fmt, limit=limit)
                try:
                    plan = m.EFFECTS[name].build(info, arg, work) if name else m.Plan()
                    row["plan"] = dc.asdict(plan)
                    row["out"] = fmt or m.default_output(info, plan)
                    row["duration"] = m.output_duration(info, plan)
                    row["attempts"] = [dc.asdict(a) for a in
                                       m.attempts(row["out"], info, row["duration"], limit)]
                    await m.render(info, plan, work, limit=limit, fmt=fmt)
                except m.MediaError as exc:
                    row["error"] = str(exc)
                row["calls"] = calls.copy()
                rows.append(row)
        dump("render", rows, work)
        rows = []
        for info in INFOS:
            for limit in (1000, 1_500_000, LIMIT, 50*MB):
                for mode in (["fit", "compress"] if info.kind == "video" else ["fit"]):
                    calls.clear()
                    row = dict(info=dc.asdict(info), limit=limit, mode=mode)
                    try:
                        if mode == "fit":
                            path = await m.fit(info, work, limit=limit, name="out")
                        else:
                            path = await m.compress(info, ["crop=80:80:2:4"], work, limit=limit, name="out")
                        row["path"] = str(path)
                    except m.MediaError as exc:
                        row["error"] = str(exc)
                    row["calls"] = calls.copy()
                    rows.append(row)
        dump("fit", rows, work)



async def probes(work):
    calls = []
    movie = dict(codec_type="video", width=641, height=359, codec_name="h264",
                 avg_frame_rate="0/0", r_frame_rate="30000/1001", pix_fmt="yuv420p")
    audio = dict(codec_type="audio", codec_name="aac", sample_rate="48000", bit_rate="96500")
    rows = []
    for container, streams in [
        ("mov,mp4,m4a,3gp,3g2,mj2", [movie,audio]),
        ("matroska,webm", [dict(movie, color_space="reserved")]),
        ("mov,mp4", [dict(movie, codec_name="hevc", color_transfer="reserved"),audio]),
        ("mp3", [dict(movie, disposition={"attached_pic":1}),audio]),
        ("png_pipe", [dict(movie, codec_name="png", nb_frames="1")]),
        ("gif", [dict(movie, codec_name="gif", nb_frames="2")]),
        ("apng", [dict(movie, codec_name="apng")]),
        ("hls", [movie]), ("wav", []), ("avi", [dict(movie, width=0)]),
        ("image2", [dict(movie, width=8000, height=7000)]),
    ]:
        path = work / "source.bin"
        path.write_bytes(b"x")
        if container == "gif":
            Image.new("RGB",(4,4),"red").save(path,format="WEBP",save_all=True,
                append_images=[Image.new("RGB",(4,4),"blue")],duration=100)
        data = dict(format=dict(format_name=container,duration="1.500"), streams=streams)
        calls.clear()

        async def run(args, *, timeout=m.JOB_TIMEOUT, **_):
            calls.append([args,timeout])
            if args[0] == m.FFPROBE:
                return json.dumps(data)
            Path(args[-1].removeprefix("gif:")).write_bytes(b"x")
            return ""

        row = dict(bytes=list(path.read_bytes()),data=data)
        with patch.object(m,"run",run):
            try:
                row["info"] = dc.asdict(await m.probe(path))
            except m.MediaError as e:
                row["error"] = str(e)
        row["calls"] = calls.copy()
        rows.append(row)
    dump("probe",rows,work)

def helpers():
    rows = []
    for func, values in [
        (m.parse_time, ["", "ayer", "-1", "1:2:3:4", "-0", "5", "3.1S", " 1:23 ", "1:02:03",
                        "٢:٣", "１.０", "10_000", "1__0", "+1.09e2s", " .5 s", "90s", "1:99", "1:"]),
        (m.output_format, [*sorted(m.ALL_FORMATS), *m.FORMAT_ALIASES, " .JPEG", "..tIf", "", "exe"]),
        (m.ytdlp_message, ["Unsupported URL", "no suitable extractor", "private", "login", "Sign in",
                           "cookies", "not available", "404", "removed", "does not exist", "no video",
                           "no media", "larger than max-filesize", "File is larger", "does not pass filter", ""]),
        (m.clock, [-1, 0, .05, .15, .25, 59.95, 60, 65.4, 3599.99, 3600, 3661.25, 89231.5]),
        (m.human_size, [-3, 0, 0.5, 13.5, 1023.99, 1024, 1024*1.25, MB-1, MB, 10*MB, 1024**4]),
    ]:
        for value in values:
            try:
                out = func(value)
            except m.MediaError as e:
                out = str(e)
            rows.append([func.__name__, value, out])
    dump("helpers", rows)
    dump("budget", [[dc.asdict(info), kbps, m.budget_size(info, kbps), m.crf_floor(info)]
                    for info in INFOS if info.visual for kbps in [1, 64, 80, 150, 500, 1000, 1800, 5000, 30000]])
    rows = []
    for i in range(100):
        w, h = 121 + i % 2, 99 + i % 5
        shade = [0, 32, 33, 48, 49][i // 20]
        rect = (i % 5 * 5, i % 10 * 3, w-1-i%3*12, h-1-i%4*10)
        im = Image.new("L", (w, h), shade)
        draw = ImageDraw.Draw(im)
        draw.rectangle(rect, fill=200)
        if i % 7 == 0:
            draw.point((w//2, 1), 255)
        rows.append([w,h,shade,rect,i%7==0,m.find_bars(im)])
    dump("bars", rows)


def selector():
    rng = random.Random(9821)
    cases = [([], 0, LIMIT), ([yt.sound()], 60, LIMIT), ([dict(format_id="0",ext="mp4")],0,LIMIT)]
    for seconds in (10,30,60,150,213,600,1800,1801):
        cases.extend((yt.youtube(seconds),seconds,limit*MB) for limit in [1,10,50,60])
    for i in range(250):
        duration = rng.choice([0, 10, 120, 1800, 3600])
        formats = [yt.sound(),yt.sound("drc",512),yt.sound("other",160,codec="opus")]
        for j in range(rng.randint(1,7)):
            side = rng.choice([0,144,360,540,576,720,1080,2160])
            item = yt.video(str(j),side,side*16//9,rng.randint(100,11000),duration,
                rng.choice(["avc1","hvc1","bytevc1","vp09","av01","unknown","x264","mp4v",None]),
                protocol=rng.choice(["https","m3u8_native","http"]), acodec=rng.choice(["aac","none"]),
                language_preference=rng.choice([0,-1,1,-5]),has_drm=rng.randrange(10)==0,
                dynamic_range=rng.choice(["HDR","SDR",None]),fps=rng.choice([24,30,60,120,None]),
                format_note=rng.choice(["","watermarked","damaged",None]))
            if rng.randrange(3)==0:
                item["filesize_approx"]=item.pop("filesize")
            formats.append(item)
        cases.append((formats,duration,rng.choice([1,10,50])*MB))
    dump("ytpick", [[fmts,duration,limit,yt.ids(fmts,duration,limit)] for fmts,duration,limit in cases])


def texts():
    rows = []
    for w in [160,320,512,641]:
        for text in ["", "hola", "¡Qué tal! 😂 café", "A\u0301rbol, pingüino y ñ", "12345678901234567890",
                     "arriba\n\nabajo", "RTL שלום mundo", "مرحبا بالعالم", "👩‍💻👍🏽 🇵🇪 1️⃣", "hola <:gato:1234>!",
                     "cuando estás a punto de dormir", "AVATAR, café. | abajo"]:
            for style in ("caption","meme"):
                h = w*3//4
                size = max(14,w//10) if style=="caption" else max(14,min(w//7,h//5))
                content = m.clean_text(text)
                if style=="meme":
                    content=content.upper()
                font, lines, lh = m.text_block(content,style,size,w*(.92 if style=="caption" else .94))
                widths = [m.measure(ImageDraw.Draw(Image.new("L",(1,1))),s,font) for s in lines]
                im = m.caption_bar(w,text) if style=="caption" else m.meme_overlay(w,h,*m.split_two(text))
                background=Image.new("RGBA",im.size,(128,128,128,255))
                background.alpha_composite(im)
                thumb=background.convert("L").resize((32,16),Image.Resampling.BOX)
                rows.append(dict(text=text,style=style,w=w,h=h,size=size,lines=lines,widths=widths,
                                 lh=lh,dims=im.size,thumb=list(thumb.tobytes())))
    dump("text",rows)


if __name__=="__main__":
    assert set(mediacmds.EFFECT_COMMANDS)==set(m.EFFECTS)
    dump("effects",[[name,sorted(e.kinds),e.usage] for name,e in m.EFFECTS.items()])
    with tempfile.TemporaryDirectory(dir="../target-media") as directory:
        asyncio.run(pipeline(Path(directory).resolve()))
        asyncio.run(probes(Path(directory).resolve()))
    helpers()
    selector()
    texts()
