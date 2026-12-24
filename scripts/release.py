"""Assemble and publish a release, then update its Homebrew formula."""
import hashlib
import json
import os
from pathlib import Path
import re
from string import Template
import subprocess
import sys
import tarfile
import tomllib
from urllib.request import urlopen
import zipfile

repo = "nshcr/rex-im-select"
dist = Path("target/dist")
packages = {
    "arm": "rex-im-select-linux-aarch64.tar.gz",
    "intel": "rex-im-select-linux-x86_64.tar.gz",
    "macos": "rex-im-select-macos-universal.tar.gz",
    "windows": "rex-im-select-windows-x86_64.zip",
}
archives = packages.values()
manifest = "SHA256SUMS"
tag = os.environ["TAG"]
version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
if not re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", tag) or tag != f"v{version}":
    raise SystemExit(f"Expected a stable release tag matching Cargo.toml (v{version})")


def checksum_manifest(hashes):
    return "".join(f"{hashes[name]}  {name}\n" for name in archives).encode()


def check_packages(*, assemble):
    expected = archives if assemble else [*archives, manifest]
    if sorted(p.name for p in dist.iterdir()) != sorted(expected):
        raise SystemExit("Missing or unexpected release files")
    hashes = {}
    for name in archives:
        path = dist / name
        if name.endswith(".zip"):
            with zipfile.ZipFile(path) as package:
                members = package.namelist()
                if package.testzip():
                    raise SystemExit(f"Corrupt ZIP: {name}")
            binary = "rex-im-select.exe"
        else:
            binary = "rex-im-select"
            with tarfile.open(path, "r:gz") as package:
                members = package.getnames()
                if binary not in members or not package.getmember(binary).mode & 0o111:
                    raise SystemExit(f"Missing executable: {name}")
        if sorted(members) != ["LICENSE", "NOTICES.txt", binary]:
            raise SystemExit(f"Unexpected archive contents: {name}")
        hashes[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    checks = checksum_manifest(hashes)
    if assemble:
        (dist / manifest).write_bytes(checks)
    elif (dist / manifest).read_bytes() != checks:
        raise SystemExit("Archive checksums differ from the assembled release")
    hashes[manifest] = hashlib.sha256(checks).hexdigest()
    return hashes


def api(endpoint="", *args):
    data = subprocess.check_output(["gh", "api", f"repos/{repo}{endpoint}", *args])
    return json.loads(data) if data else None


def find_release():
    if os.environ["GITHUB_REPOSITORY"] != repo or os.environ["GITHUB_REF"] != "refs/heads/main":
        raise SystemExit("Publish from the official main branch only")
    # Include unpublished drafts. Recheck and publish the selected release by ID.
    pages = api("/releases?per_page=100", "--paginate", "--slurp")
    matches = [r for page in pages for r in page if r["tag_name"] == tag]
    if len(matches) > 1:
        raise SystemExit("Multiple releases for this tag")
    release = matches[0] if matches else None
    check_target(release)
    return release


def check_target(release):
    sha = os.environ["GITHUB_SHA"]
    if api()["visibility"] != "public" or api("/commits/main")["sha"] != sha:
        raise SystemExit("Publish from the current public main commit only")
    refs = api(f"/git/matching-refs/tags/{tag}")
    targets = [r["object"]["sha"] for r in refs if r["ref"] == f"refs/tags/{tag}"]
    if release is None:
        if targets:
            raise SystemExit("Tag already exists without a release")
    elif release["tag_name"] != tag or release["prerelease"]:
        raise SystemExit("Expected a stable release for this tag")
    elif release["draft"]:
        if release["target_commitish"] != sha or targets:
            raise SystemExit("Draft does not target this commit or tag already exists")
    elif targets != [sha]:
        raise SystemExit("Published tag does not point to this commit")


def missing_assets(release, expected, *, recover=False):
    assets = {a["name"]: a for a in release["assets"]}
    if len(assets) != len(release["assets"]) or not assets.keys() <= expected.keys():
        raise SystemExit("Unexpected release assets")
    # GitHub can leave empty placeholders after interrupted uploads.
    placeholders = []
    for name, asset in assets.items():
        if recover and asset["state"] == "starter" and asset["size"] == 0 and not asset.get("digest"):
            placeholders.append(name)
        elif asset["state"] != "uploaded" or asset.get("digest") != f"sha256:{expected[name]}":
            raise SystemExit(f"Release asset differs from this build: {name}")
    for name in placeholders:
        api(f"/releases/assets/{assets.pop(name)['id']}", "--method", "DELETE")
    return [dist / name for name in expected if name not in assets]


def publish():
    expected = check_packages(assemble=False)
    release = find_release() or api(
        "/releases", "-f", f"tag_name={tag}", "-f", f"name={tag}",
        "-f", f"target_commitish={os.environ['GITHUB_SHA']}",
        "-F", "draft=true", "-F", "generate_release_notes=true",
    )
    if release["draft"]:
        endpoint = f"/releases/{release['id']}"
        missing = missing_assets(release, expected, recover=True)
        if missing:
            subprocess.run(["gh", "release", "upload", tag, "--repo", repo, *missing], check=True)
        current = api(endpoint)
        check_target(current)
        if current["id"] != release["id"] or missing_assets(current, expected):
            raise SystemExit("Draft changed or uploads are incomplete")
        if not current["draft"]:
            return
        release = api(endpoint, "--method", "PATCH", "-F", "draft=false")
        check_target(release)
    if release["draft"] or missing_assets(release, expected):
        raise SystemExit("Could not verify the published release")


def update_formula():
    release = find_release()
    if not release or release["draft"]:
        raise SystemExit("Expected a published release")

    # Verify the exact files available to Homebrew without sending credentials.
    hashes = {}
    for name in [*archives, manifest]:
        with urlopen(f"https://github.com/{repo}/releases/download/{tag}/{name}", timeout=60) as asset:
            hashes[name] = hashlib.file_digest(asset, "sha256").hexdigest()
    if hashes[manifest] != hashlib.sha256(checksum_manifest(hashes)).hexdigest():
        raise SystemExit("Published archives do not match SHA256SUMS")
    if missing_assets(release, hashes):
        raise SystemExit("Incomplete public release")

    formula = Path("tap/Formula/rex-im-select.rb")
    if formula.parent.is_symlink() or formula.is_symlink():
        raise SystemExit("Unexpected symlink at formula destination")
    template = Template(Path("scripts/formula.rb.in").read_text())
    candidate = template.substitute(
        version=version, manifest=hashes[manifest],
        **{key: hashes[name] for key, name in packages.items()},
    )
    if formula.exists():
        current = formula.read_text()
        if current == candidate:
            return
        versions = re.findall(r'^  version "([0-9]+\.[0-9]+\.[0-9]+)"$', current, re.MULTILINE)
        if len(versions) != 1:
            raise SystemExit("Cannot identify the existing formula version")
        if tuple(map(int, version.split("."))) <= tuple(map(int, versions[0].split("."))):
            raise SystemExit("Refusing to change a published version or downgrade the formula")
    formula.parent.mkdir(exist_ok=True)
    formula.write_text(candidate)


match sys.argv[1]:
    case "preflight":
        current = find_release() if os.environ["PUBLISH"] == "true" else None
        reuse = bool(current and not current["draft"])
        if reuse and sorted(a["name"] for a in current["assets"]) != sorted([*archives, manifest]):
            raise SystemExit("Unexpected assets on the published release")
        print(f"reuse={str(reuse).lower()}")
    case "assemble":
        check_packages(assemble=True)
    case "publish":
        publish()
    case "tap":
        update_formula()
    case _:
        raise SystemExit("Expected preflight, assemble, publish or tap")
