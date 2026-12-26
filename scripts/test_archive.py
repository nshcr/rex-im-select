"""Check that packaging depends only on the three input files' contents."""
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
import zipfile

from archive import pack


class ArchiveTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.inputs = [self.root / name for name in ("program", "notices", "license")]
        for path in self.inputs:
            path.write_bytes(path.name.encode())

    def test_repeatable_archives(self):
        for suffix in (".tar.gz", ".zip"):
            with self.subTest(suffix=suffix):
                outputs = []
                for i in (0, 1):
                    for path in self.inputs:
                        os.utime(path, (0, 1000000000 * i))
                        path.chmod(0o600 if i else 0o755)
                    output = self.root / f"package-{i}{suffix}"
                    pack(output, *self.inputs)
                    outputs.append(output.read_bytes())
                self.assertEqual(*outputs)
                if suffix == ".zip":
                    with zipfile.ZipFile(output) as package:
                        files = [(m.filename, m.external_attr >> 16 & 0o777, package.read(m))
                                 for m in package.infolist()]
                    binary = "rex-im-select.exe"
                else:
                    with tarfile.open(output) as package:
                        files = [(m.name, m.mode, package.extractfile(m).read()) for m in package]
                    binary = "rex-im-select"
                self.assertEqual(files, [(binary, 0o755, b"program"), ("LICENSE", 0o644, b"license"),
                                         ("NOTICES.txt", 0o644, b"notices")])

    def test_missing_input_preserves_previous_archive(self):
        self.inputs[1].unlink()
        for suffix in (".tar.gz", ".zip"):
            output = self.root / ("previous" + suffix)
            output.write_bytes(b"previous")
            with self.assertRaises(FileNotFoundError):
                pack(output, *self.inputs)
            self.assertEqual(output.read_bytes(), b"previous")
