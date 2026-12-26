"""Assemble and publish a release, then update its Homebrew formula."""
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import stat
from string import Template
import subprocess
import sys
import tarfile
import tomllib
from urllib.request import urlopen
import zipfile
import zlib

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
release_files = (*archives, manifest)
version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
tag = f"v{version}"


def checksum_manifest(hashes):
    return "".join(f"{hashes[name]}  {name}\n" for name in archives).encode()


def check_packages(*, assemble):
    expected = archives if assemble else release_files
    if sorted(p.name for p in dist.iterdir()) != sorted(expected):
        raise SystemExit("Missing or unexpected release files")
    hashes = {}
    for name in archives:
        path = dist / name
        if name.endswith(".zip"):
            with zipfile.ZipFile(path) as package:
                members = package.namelist()
                for member in package.infolist():
                    # ZIP writers may omit the Unix file type.
                    kind = stat.S_IFMT(member.external_attr >> 16)
                    if not member.file_size or kind not in (0, stat.S_IFREG):
                        raise SystemExit(f"Invalid archive member: {name}/{member.filename}")
                if package.testzip():
                    raise SystemExit(f"Corrupt ZIP: {name}")
            binary = "rex-im-select.exe"
        else:
            binary = "rex-im-select"
            try:
                with gzip.open(path) as stream, tarfile.open(fileobj=stream, mode="r:") as package:
                    members = package.getnames()
                    for member in package:
                        if not member.isfile() or not member.size:
                            raise SystemExit(f"Invalid archive member: {name}/{member.name}")
                    if binary not in members or not package.getmember(binary).mode & 0o111:
                        raise SystemExit(f"Missing executable: {name}")
                    # Tar ends before the gzip trailer. Read to EOF to verify CRC and size.
                    while stream.read(65536):
                        pass
            except (EOFError, gzip.BadGzipFile, zlib.error, tarfile.TarError) as error:
                raise SystemExit(f"Corrupt tar.gz: {name}: {error}") from error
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


def asset_hashes(release):
    assets = {a["name"]: a for a in release["assets"]}
    if len(assets) != len(release["assets"]) or not assets.keys() <= set(release_files):
        raise SystemExit("Unexpected release assets")
    hashes = {}
    for name, asset in assets.items():
        digest = asset.get("digest") or ""
        # An interrupted upload can leave an empty placeholder on a draft.
        if release["draft"] and asset["state"] == "starter" and asset["size"] == 0 and not digest:
            continue
        if asset["state"] != "uploaded" or asset["size"] <= 0 or not re.fullmatch("sha256:[0-9a-f]{64}", digest):
            raise SystemExit(f"Invalid release asset: {name}")
        hashes[name] = digest.removeprefix("sha256:")
    if not release["draft"]:
        if hashes.keys() != set(release_files):
            raise SystemExit("Incomplete public release")
        if hashes[manifest] != hashlib.sha256(checksum_manifest(hashes)).hexdigest():
            raise SystemExit("Published archive digests do not match SHA256SUMS")
    return hashes


def missing_assets(release, expected, *, recover=False):
    hashes = asset_hashes(release)
    for name, digest in hashes.items():
        if digest != expected[name]:
            raise SystemExit(f"Release asset differs from this build: {name}")
    # Delete placeholders only after all completed uploads match this build.
    if recover and release["draft"]:
        for asset in release["assets"]:
            if asset["state"] == "starter":
                api(f"/releases/assets/{asset['id']}", "--method", "DELETE")
    return [dist / name for name in expected if name not in hashes]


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

    hashes = asset_hashes(release)

    # Check the public downloads independently of the authenticated API.
    def verify_download(name):
        url = f"https://github.com/{repo}/releases/download/{tag}/{name}"
        with urlopen(url, timeout=60) as asset:
            if hashlib.file_digest(asset, "sha256").hexdigest() != hashes[name]:
                raise SystemExit(f"Public download differs from the release: {name}")

    with ThreadPoolExecutor(max_workers=len(release_files)) as pool:
        list(pool.map(verify_download, release_files))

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


if __name__ == "__main__":
    if os.environ.get("TAG") != tag or not re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", tag):
        raise SystemExit(f"Expected a stable release tag matching Cargo.toml ({tag})")
    match sys.argv[1]:
        case "preflight":
            current = find_release() if os.environ["PUBLISH"] == "true" else None
            reuse = bool(current and not current["draft"])
            if current:
                asset_hashes(current)
            print(f"reuse={str(reuse).lower()}")
        case "assemble":
            check_packages(assemble=True)
        case "publish":
            publish()
        case "tap":
            update_formula()
        case _:
            raise SystemExit("Expected preflight, assemble, publish or tap")
