"""Fetch official brand SVGs from Wikimedia Commons and rasterize them to
64x64 PNGs in assets/providers/ using headless Chrome.

Run from the repository root (needs Google Chrome installed and Pillow):
    python scripts/fetch_brand_icons.py
"""

from __future__ import annotations

import os
import subprocess
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

from PIL import Image

OUT_DIR = Path(__file__).resolve().parent.parent / "assets" / "providers"

# output slug -> Wikimedia Commons file title
BRAND_FILES = {
    "drive": "Google_Drive_icon_(2020).svg",
    "google-photos": "Google_Photos_icon_(2020-2025).svg",
    "onedrive": "Microsoft_OneDrive_Icon_(2025_-_present).svg",
    "protondrive": "Proton_Drive_Logo.svg",
    "yandex": "YandexDisk.svg",
}

# Some Commons files are wide icon+wordmark logos: crop their viewBox to the
# square symbol so it stays legible at 64px.
VIEWBOX_OVERRIDES = {
    "protondrive": "0 0 216.534 216.534",
}

CHROME_CANDIDATES = [
    Path(os.environ.get("ProgramFiles", r"C:\Program Files"))
    / "Google/Chrome/Application/chrome.exe",
    Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
    / "Google/Chrome/Application/chrome.exe",
    Path(os.environ.get("LOCALAPPDATA", ""))
    / "Google/Chrome/Application/chrome.exe",
    Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
    / "Microsoft/Edge/Application/msedge.exe",
]


def find_browser() -> str:
    for c in CHROME_CANDIDATES:
        if c.is_file():
            return str(c)
    raise SystemExit("Chrome/Edge not found for SVG rasterization")


def download_svg(title: str, dest: Path) -> None:
    url = "https://commons.wikimedia.org/wiki/Special:FilePath/" + urllib.parse.quote(
        title
    )
    req = urllib.request.Request(url, headers={"User-Agent": "rdrive-dev/0.2"})
    with urllib.request.urlopen(req, timeout=25) as resp:
        dest.write_bytes(resp.read())


def rasterize(browser: str, svg: Path, out_png: Path, slug: str) -> None:
    import re

    svg_text = svg.read_text(encoding="utf-8", errors="ignore")
    # Force the SVG to fill the 256x256 viewport regardless of its intrinsic
    # width/height attributes, preserving aspect ratio (transparent padding).
    m = re.search(r"<svg\b([^>]*)>", svg_text, flags=re.IGNORECASE | re.DOTALL)
    if not m:
        raise ValueError("no <svg> root")
    attrs = re.sub(
        r"\s(width|height)\s*=\s*\"[^\"]*\"", "", m.group(1), flags=re.IGNORECASE
    )
    if slug in VIEWBOX_OVERRIDES:
        attrs = re.sub(
            r"\sviewBox\s*=\s*\"[^\"]*\"",
            f' viewBox="{VIEWBOX_OVERRIDES[slug]}"',
            attrs,
            flags=re.IGNORECASE,
        )
    fixed = (
        f'<svg{attrs} width="256" height="256" '
        'preserveAspectRatio="xMidYMid meet">'
    )
    body = svg_text[: m.start()] + fixed + svg_text[m.end() :]
    with tempfile.TemporaryDirectory() as tmp:
        html = Path(tmp) / "icon.html"
        html.write_text(
            "<!doctype html><html><head><style>"
            "html,body{margin:0;padding:0;background:transparent;overflow:hidden}"
            "</style></head><body>" + body + "</body></html>",
            encoding="utf-8",
        )
        shot = Path(tmp) / "shot.png"
        subprocess.run(
            [
                browser,
                "--headless=new",
                "--disable-gpu",
                "--hide-scrollbars",
                "--allow-file-access-from-files",
                "--default-background-color=00000000",
                "--force-device-scale-factor=1",
                "--window-size=256,256",
                f"--screenshot={shot}",
                html.as_uri(),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=60,
        )
        with Image.open(shot) as img:
            icon = img.convert("RGBA").resize((64, 64), Image.Resampling.LANCZOS)
            icon.save(out_png)


def main() -> None:
    browser = find_browser()
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        for slug, title in BRAND_FILES.items():
            svg = Path(tmp) / f"{slug}.svg"
            for attempt in range(3):
                try:
                    download_svg(title, svg)
                    rasterize(browser, svg, OUT_DIR / f"{slug}.png", slug)
                    print(f"ok {slug}: {title}")
                    break
                except Exception as exc:  # noqa: BLE001
                    if attempt == 2:
                        print(f"failed {slug} ({title}): {exc}")
                    else:
                        import time

                        time.sleep(2.0)


if __name__ == "__main__":
    main()
