"""Offline checks for release retries and Homebrew updates."""
from contextlib import chdir
import hashlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import release


class PublishTests(unittest.TestCase):
    def setUp(self):
        template = Path("scripts/formula.rb.in").read_text()
        root = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(chdir(root))
        Path("tap").mkdir()
        Path("scripts").mkdir()
        Path("scripts/formula.rb.in").write_text(template)
        self.files = {name: name.encode() for name in release.archives}
        self.hashes = {name: hashlib.sha256(data).hexdigest() for name, data in self.files.items()}
        checks = release.checksum_manifest(self.hashes)
        self.files[release.manifest] = checks
        self.hashes[release.manifest] = hashlib.sha256(checks).hexdigest()
        self.published = {
            "id": 42, "draft": False,
            "assets": [
                dict(id=i, name=name, state="uploaded", size=len(self.files[name]), digest=f"sha256:{digest}")
                for i, (name, digest) in enumerate(self.hashes.items())
            ],
        }
        self.find = self.enterContext(patch.object(release, "find_release", return_value=self.published))
        self.api = self.enterContext(patch.object(release, "api"))
        self.upload = self.enterContext(patch.object(release.subprocess, "run"))
        self.enterContext(patch.object(release, "check_packages", return_value=self.hashes))
        self.download = self.enterContext(patch.object(release, "urlopen"))
        self.download.side_effect = lambda url, timeout: io.BytesIO(self.files[url.split("/")[-1]])

    def test_resume_only_missing_and_interrupted_uploads(self):
        assets = self.published["assets"]
        placeholder = dict(assets[1], state="starter", size=0, digest=None)
        self.find.return_value = dict(self.published, draft=True, assets=[assets[0], placeholder])
        self.api.side_effect = [None, dict(self.published, draft=True), self.published]
        with patch.object(release, "check_target"):
            release.publish()
        self.assertEqual(self.api.call_args_list[0].args, ("/releases/assets/1", "--method", "DELETE"))
        self.assertEqual(self.api.call_args_list[-1].args, ("/releases/42", "--method", "PATCH", "-F", "draft=false"))
        self.upload.assert_called_once_with([
            "gh", "release", "upload", release.tag, "--repo", release.repo,
            *(release.dist / a["name"] for a in assets[1:]),
        ], check=True)

    def test_conflict_blocks_deletion_and_upload(self):
        first, second = self.published["assets"][:2]
        self.find.return_value = dict(self.published, draft=True, assets=[
            dict(first, state="starter", size=0, digest=None), dict(second, digest=first["digest"]),
        ])
        with self.assertRaises(SystemExit):
            release.publish()
        self.api.assert_not_called()
        self.upload.assert_not_called()

    def test_completed_release_is_read_only(self):
        release.publish()
        self.api.assert_not_called()
        self.upload.assert_not_called()

    def test_incomplete_upload_never_publishes(self):
        draft = dict(self.published, draft=True, assets=self.published["assets"][:-1])
        self.find.return_value = self.api.return_value = draft
        with patch.object(release, "check_target"), self.assertRaisesRegex(SystemExit, "incomplete"):
            release.publish()
        self.api.assert_called_once_with("/releases/42")

    def test_invalid_public_metadata_blocks_downloads(self):
        asset = self.published["assets"][0]
        for change in (dict(size=0), dict(state="starter"), dict(digest="sha256:" + "0" * 64)):
            with self.subTest(change=change):
                self.download.reset_mock()
                with patch.dict(asset, change), self.assertRaises(SystemExit):
                    release.update_formula()
                self.download.assert_not_called()

    def test_formula_retry_and_tampered_download(self):
        formula = Path("tap/Formula/rex-im-select.rb")
        release.update_formula()
        rendered = formula.read_text()
        self.assertEqual(self.download.call_count, len(self.files))
        self.assertIn(self.hashes[release.manifest], rendered)
        with patch.object(Path, "write_text") as write:
            release.update_formula()
            write.assert_not_called()
        formula.write_text(rendered + "# edited\n")
        with self.assertRaisesRegex(SystemExit, "Refusing"):
            release.update_formula()
        self.files[release.packages["windows"]] = b"tampered"
        with self.assertRaisesRegex(SystemExit, "rex-im-select-windows"):
            release.update_formula()
        self.assertEqual(formula.read_text(), rendered + "# edited\n")
