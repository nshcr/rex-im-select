"""Collect release notices from the locked Cargo sources for all shipped platforms."""
from collections import defaultdict
import json
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[1]
platforms = [
    "aarch64-apple-darwin", "x86_64-apple-darwin",
    "aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl",
    "x86_64-pc-windows-gnu",
]
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1",
     *(f"--filter-platform={platform}" for platform in platforms)], cwd=root,
))
print("Rust dependencies across release targets\n")
notices = defaultdict(list)
for package in metadata["packages"]:
    if package["id"] == metadata["resolve"]["root"]:
        continue
    name = package["name"]
    label = f'{name} {package["version"]}'
    directory = Path(package["manifest_path"]).parent
    files = {p.name.lower(): p for p in directory.iterdir() if p.is_file()}
    terms = package["license"] or ""
    # Select MIT where offered. unicode-ident also licenses its data separately.
    if terms == "(MIT OR Apache-2.0) AND Unicode-3.0":
        notices[files["license-unicode"].read_text(encoding="utf-8").strip()].append(label)
    elif "MIT" not in terms.split(" OR "):
        raise SystemExit(f"Review license for {label}: {terms}")
    mit = files.get("license-mit") or files.get("license")
    if mit:
        text = mit.read_text(encoding="utf-8").strip()
        if "permission is hereby granted" not in text.lower():
            raise SystemExit(f"Review unexpected MIT text for {label}")
        notices[text].append(label)
    elif name in ("objc2", "objc2-encode"):
        # The published crates point to the workspace MIT license.
        revision = json.loads(files[".cargo_vcs_info.json"].read_text())["git"]["sha1"]
        link = f'{package["repository"]}/blob/{revision}/LICENSE.md'
        authors = ", ".join(package["authors"])
        notices[f"{authors}\nLicensed under the MIT terms in LICENSE."].append(f"{label} ({link})")
    else:
        raise SystemExit(f"Missing MIT text for {label}")
    if "copyright" in files:
        notices[files["copyright"].read_text(encoding="utf-8").strip()].append(label)

for body, labels in notices.items():
    print("-" * 72)
    print(*labels, sep="\n")
    print("\n" + body + "\n")
