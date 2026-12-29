"""Compare CRT image layers with the working copy without running the images.

Use Python 3.10+ and local Docker images. The temporary archive is removed.
Only counts and public image/asset hashes are written. Run in the CRT checkout.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inspect_image(tag, role):
    image_id = subprocess.check_output(["docker", "image", "inspect", tag, "--format",
                                       "{{.Id}}"], text=True).strip()
    seen = {}
    with tempfile.TemporaryDirectory(prefix="crt-image-") as root:
        archive = Path(root) / "image.tar"
        subprocess.run(["docker", "image", "save", "-o", archive, tag], check=True)
        with tarfile.open(archive, "r:*") as bundle:
            manifest = json.load(bundle.extractfile("manifest.json"))
            require(len(manifest) == 1, "Expected just one image")
            layers = manifest[0]["Layers"]
            for name in layers:
                stream = bundle.extractfile(name)
                with tarfile.open(fileobj=stream, mode="r|*") as layer:
                    for row in layer:
                        path = row.name.removeprefix("./").lstrip("/")
                        if not path.startswith(("opt/crt/", "usr/share/doc/crt/",
                                                "usr/share/doc/crt-gateway/")):
                            continue
                        if row.isdir():
                            continue
                        # The original local image contains two documentation links.
                        # Compare their literal targets without resolving or extracting them.
                        if role == "local" and row.issym() and path in (
                                "opt/crt/data/json/external_tileset/README.md",
                                "opt/crt/data/json/mapgen/lab/README.md"):
                            require(os.readlink(path.removeprefix("opt/crt/")) == row.linkname,
                                    "Local documentation link changed")
                            continue
                        require(row.isfile(), f"Unexpected link or special file in {role}")
                        seen[path] = digest(layer.extractfile(row).read())
                        if role == "private" and path.startswith("opt/crt/"):
                            require(path.startswith(("opt/crt/data/json/", "opt/crt/lang/",
                                                     "opt/crt/crates/crt/web/")),
                                    "Nonessential data in a private image layer")
                            require(path.endswith((".json", ".jsonc", ".po", ".mo",
                                                   ".html", ".css", ".js"))
                                    or path.startswith("opt/crt/crates/crt/web/fonts/"),
                                    "Unexpected private image file type")
    result = {"id": image_id, "layers_checked": len(layers)}
    if role == "gateway":
        expected = {"usr/share/doc/crt-gateway/go.txt", "usr/share/doc/crt-gateway/websocket.txt"}
        require(set(seen) == expected, "Unexpected gateway notices or game content")
        return dict(result, notices=sorted(seen))
    require(seen.get("usr/share/doc/crt/LICENSE.txt") == digest(Path("LICENSE.txt").read_bytes()),
            "Project license mismatch")
    for p in Path("data/json").rglob("*"):
        if p.is_file() and p.suffix in (".json", ".jsonc"):
            require(seen.get("opt/crt/" + str(p)) == digest(p.read_bytes()), "Catalog mismatch")
    # Both clients must ship the complete creator, gameplay and lobby module
    # graphs. A missing import leaves the browser blank despite a healthy HTTP root.
    # The fonts come with the note about their licenses.
    root = Path("crates/crt/web")
    web = {f"opt/crt/{p}": digest(p.read_bytes())
           for p in [*root.iterdir(), *(root / "fonts").iterdir()]
           if p.is_file() and (p.suffix in (".js", ".html", ".css") or p.parent.name == "fonts")}
    require(web and {k: v for k, v in seen.items() if k.startswith("opt/crt/crates/crt/web/")} == web,
            f"Browser assets differ from the source in the {role} image")
    files = [k for k in seen if k.startswith("opt/crt/")]
    png = [k for k in files if k.lower().endswith(".png")]
    sound = [k for k in files if k.lower().endswith(".ogg")]
    records = [k for k in files if k.startswith("opt/crt/data/json/") and
               k.endswith((".json", ".jsonc"))]
    require(len(records) > 0, "Missing catalog")
    if role == "private":
        require(not png and not sound, "Private image has media")
        require(all(k.endswith((".json", ".jsonc")) for k in files if k.startswith("opt/crt/data/")),
                "Unexpected private game record")
    else:
        assets = {f"opt/crt/{p}": digest(p.read_bytes())
                  for pattern in ("gfx/*/*.png", "data/json/**/*.png", "data/mods/**/*.png",
                                  "data/sound/**/*.ogg") for p in Path(".").glob(pattern)}
        require(len(assets) > 0 and {k: seen[k] for k in png + sound} == assets,
                "Local media differs from the source")
        require(sum(path.endswith("/tileset.txt") for path in files) == 9,
                "Local tileset count changed")
    return dict(result, checked_catalog_files=len(records), web=len(web), png=len(png), ogg=len(sound))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--world-image", required=True)
    p.add_argument("--gateway-image", required=True)
    p.add_argument("--runtime-image", required=True)
    args = p.parse_args()
    require(Path("data/json/achievements.json").is_file(), "Run from the CRT checkout")
    roles = {"private": args.world_image, "gateway": args.gateway_image, "local": args.runtime_image}
    print(json.dumps({role: inspect_image(tag, role) for role, tag in roles.items()}, indent=2))


if __name__ == "__main__":
    main()
