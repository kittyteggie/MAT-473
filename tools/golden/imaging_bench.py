"""Rendimiento de images.py, chat/media.py y uwuframe.py con los archivos de cargo bench."""
import asyncio
import io
import os
import statistics
import sys
import time
from pathlib import Path

from PIL import Image

sys.path.insert(0, str(Path.cwd()))
from tagbot import images, uwuframe
from tagbot.chat import media

root = Path(os.environ.get("CARGO_TARGET_DIR", "../target-imaging"))
jpg, png, gif = [(root / ("bench." + ext)).read_bytes() for ext in ["jpg", "png", "gif"]]
source = images.SourceImage(png, "image/png", "foto.png")
picture = Image.open(io.BytesIO(jpg))
picture.load()


async def main():
    for name in ["fit", "prepare", "for_upload", "add_frame"]:
        times = []
        for _ in range(11):
            if name == "fit":
                image = picture.copy()
            start = time.perf_counter()
            if name == "fit":
                media.fit(image)
            if name == "prepare":
                assert media.prepare(jpg) is not None
            if name == "for_upload":
                assert (await images.for_upload([source]))[0].mime == "image/jpeg"
            if name == "add_frame":
                assert uwuframe.add_frame(gif, 10_000_000) is not None
            times.append((time.perf_counter() - start) * 1000)
        print(name, statistics.median(times[1:]), "ms")


if __name__ == "__main__":
    asyncio.run(main())
