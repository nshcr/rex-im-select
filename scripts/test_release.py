"""Exercise release assembly and the pre-upload checks without GitHub access."""
import hashlib
import io
from pathlib import Path
import stat
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import release


class PackageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dist = Path(tmp.name)
        self.enterContext(patch.object(release, "dist", self.dist))
        for name in release.packages.values():
            self.archive(name)

    def archive(self, name, data=b"executable", mode=stat.S_IFREG | 0o755):
        docs = {"LICENSE": b"license", "NOTICES.txt": b"notices"}
        if name.endswith(".zip"):
            with zipfile.ZipFile(self.dist / name, "w") as archive:
                for filename, content in docs.items():
                    archive.writestr(filename, content)
                member = zipfile.ZipInfo("rex-im-select.exe")
                member.create_system = 3
                member.external_attr = mode << 16
                archive.writestr(member, data)
        else:
            with tarfile.open(self.dist / name, "w:gz") as archive:
                for filename, content in {**docs, "rex-im-select": data}.items():
                    member = tarfile.TarInfo(filename)
                    if filename == "rex-im-select":
                        member.mode = stat.S_IMODE(mode)
                        if stat.S_ISLNK(mode):
                            member.type = tarfile.SYMTYPE
                            member.linkname = "LICENSE"
                            content = b""
                    member.size = len(content)
                    archive.addfile(member, io.BytesIO(content))

    def test_manifest_and_tampering(self):
        release.check_packages(assemble=True)
        expected = "".join(
            f"{hashlib.sha256((self.dist / name).read_bytes()).hexdigest()}  {name}\n"
            for name in release.packages.values()
        )
        self.assertEqual((self.dist / "SHA256SUMS").read_text(), expected)
        release.check_packages(assemble=False)
        self.archive(release.packages["windows"], b"changed")
        with self.assertRaisesRegex(SystemExit, "checksums differ"):
            release.check_packages(assemble=False)

    def test_invalid_gzip_trailer_blocks_assembly(self):
        name = release.packages["macos"]
        path = self.dist / name
        data = path.read_bytes()
        for error, damaged in [
            ("missing trailer", data[:-8]),
            ("wrong CRC", data[:-8] + bytes([data[-8] ^ 1]) + data[-7:]),
        ]:
            with self.subTest(error=error):
                (self.dist / release.manifest).unlink(missing_ok=True)
                path.write_bytes(damaged)
                with self.assertRaisesRegex(SystemExit, r"Corrupt tar\.gz"):
                    release.check_packages(assemble=True)
                self.assertFalse((self.dist / release.manifest).exists())

    def test_invalid_binaries(self):
        for platform in ("macos", "windows"):
            name = release.packages[platform]
            for invalid in ({"data": b""}, {"mode": stat.S_IFLNK | 0o777}):
                with self.subTest(platform=platform, invalid=invalid):
                    self.archive(name, **invalid)
                    with self.assertRaisesRegex(SystemExit, "Invalid archive member"):
                        release.check_packages(assemble=True)
                    self.assertFalse((self.dist / "SHA256SUMS").exists())
            self.archive(name)
