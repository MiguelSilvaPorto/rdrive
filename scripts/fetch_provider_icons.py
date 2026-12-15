"""Download provider icons (64x64 PNG) into assets/providers.

Uses Google's favicon service; run once during development. Icons are embedded
in the app binary via include_bytes! in rdrive-ui/src/widgets.rs.
"""

from __future__ import annotations

import re
import urllib.parse
import urllib.request
from pathlib import Path

OUT_DIR = Path(__file__).resolve().parent.parent / "assets" / "providers"

# rclone provider id -> service domain used for its favicon
PROVIDERS = {
    "drive": "drive.google.com",
    "google photos": "photos.google.com",
    "onedrive": "onedrive.live.com",
    "dropbox": "dropbox.com",
    "box": "box.com",
    "pcloud": "pcloud.com",
    "yandex": "disk.yandex.com",
    "mega": "mega.nz",
    "hidrive": "hidrive.com",
    "protondrive": "proton.me",
    "koofr": "koofr.eu",
    "seafile": "seafile.com",
    "storj": "storj.io",
    "s3": "aws.amazon.com",
    "azurefiles": "azure.microsoft.com",
    "azureblob": "azure.microsoft.com",
    "sharepoint": "sharepoint.com",
    "zoho": "zoho.com",
    "kdrive": "infomaniak.com",
    "jottacloud": "jottacloud.com",
    "putio": "put.io",
    "premiumizeme": "premiumize.me",
    "mailru": "mail.ru",
    "sharefile": "sharefile.com",
    "google cloud storage": "cloud.google.com",
    "b2": "backblaze.com",
    "swift": "openstack.org",
    "webdav": "webdav.org",
    "sftp": "openssh.com",
    "ftp": "filezilla-project.org",
    "smb": "samba.org",
    "local": "microsoft.com",
    "cloudinary": "cloudinary.com",
    "fichier": "1fichier.com",
    "internetarchive": "archive.org",
    "pixeldrain": "pixeldrain.com",
    "ulozto": "uloz.to",
    "filefabric": "filefabric.com",
    "filescom": "files.com",
    "imagekit": "imagekit.io",
    "linkbox": "linkbox.com",
    "huaweidrive": "huawei.com",
    "internxt": "internxt.com",
    "pikpak": "mypikpak.com",
    "gofile": "gofile.io",
    "filen": "filen.io",
    "sia": "sia.tech",
    "terabox": "terabox.com",
}


def slugify(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    seen_files: set[str] = set()
    ok = 0
    for provider, domain in PROVIDERS.items():
        slug = slugify(provider)
        if slug in seen_files:
            continue
        seen_files.add(slug)
        url = "https://www.google.com/s2/favicons?" + urllib.parse.urlencode(
            {"domain": domain, "sz": 64}
        )
        out = OUT_DIR / f"{slug}.png"
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(req, timeout=15) as resp:
                data = resp.read()
            if data.startswith(b"\x89PNG"):
                out.write_bytes(data)
                ok += 1
            else:
                print(f"not PNG for {provider}: {data[:20]!r}")
        except Exception as exc:  # noqa: BLE001
            print(f"failed {provider}: {exc}")
    print(f"Downloaded {ok} icons to {OUT_DIR}")


if __name__ == "__main__":
    main()
