"""Build a release archive without copying timestamps, owner IDs or local paths."""
import gzip
from pathlib import Path
import stat
import sys
import tarfile
import tempfile
import zipfile


def pack(output, binary, notices, license_path):
    windows = output.suffix == ".zip"
    if not windows and not output.name.endswith(".tar.gz"):
        raise SystemExit("Expected a .zip or .tar.gz archive")
    files = [
        ("rex-im-select.exe" if windows else "rex-im-select", binary, 0o755),
        ("LICENSE", license_path, 0o644),
        ("NOTICES.txt", notices, 0o644),
    ]
    # Replace the old archive only after compression and close both succeed.
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        staged = Path(tmp) / output.name
        if windows:
            with zipfile.ZipFile(staged, "w") as archive:
                for name, path, mode in files:
                    member = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
                    member.create_system = 3
                    member.external_attr = (stat.S_IFREG | mode) << 16
                    archive.writestr(member, path.read_bytes(), zipfile.ZIP_DEFLATED)
        else:
            with staged.open("wb") as raw, gzip.GzipFile(
                filename="", mode="wb", fileobj=raw, mtime=0, compresslevel=6
            ) as compressed, tarfile.open(fileobj=compressed, mode="w") as archive:
                for name, path, mode in files:
                    member = tarfile.TarInfo(name)
                    member.mode = mode
                    member.size = path.stat().st_size
                    with path.open("rb") as source:
                        archive.addfile(member, source)
        staged.replace(output)


if __name__ == "__main__":
    if len(sys.argv) != 5:
        raise SystemExit("usage: archive.py OUTPUT BINARY NOTICES LICENSE")
    pack(*map(Path, sys.argv[1:]))
