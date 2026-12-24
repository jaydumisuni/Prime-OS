import importlib.util
from pathlib import Path
import tempfile
import unittest
import shutil
import json
import hashlib

BASE = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("component", BASE / "image/scripts/install-prime-files.py")
component = importlib.util.module_from_spec(spec)
spec.loader.exec_module(component)


class PrimeFilesComponent(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "rootfs"
        self.bundle = Path(self.temp.name) / "bundle"
        shutil.copytree(BASE / "image/components/prime-files", self.bundle)
        # This validates packaging only; not a Prime Files runtime or qualification.
        binary = self.bundle / "prime-files"
        shutil.copy("/bin/true", binary)
        self.digest = hashlib.sha256(binary.read_bytes()).hexdigest()
        lock = json.loads((self.bundle / "lock.json").read_text())
        self.receipt = dict(schema="prime.component-native.v1",
                            source_revision=lock["revision"], substrate=lock["substrate"],
                            architecture=lock["architecture"], sha256=self.digest)
        self.write_receipt()

    def write_receipt(self):
        (self.bundle / "native-receipt.json").write_text(json.dumps(self.receipt))

    def test_p1_excludes_component(self):
        self.assertFalse(component.install(self.root, self.bundle, enabled=False, digest=""))
        self.assertFalse(self.root.exists())

    def test_desktop_component_installs_mime_default(self):
        mime = self.root / "usr/share/applications/mimeapps.list"
        mime.parent.mkdir(parents=True)
        mime.write_text("[Default Applications]\ntext/plain=editor.desktop;\n")
        self.assertTrue(component.install(self.root, self.bundle, enabled=True, digest=self.digest))
        self.assertIn("inode/directory=prime-files.desktop;", mime.read_text())
        self.assertIn("text/plain=editor.desktop;", mime.read_text())
        desktop = self.root / "usr/share/applications/prime-files.desktop"
        self.assertIn("Exec=/usr/libexec/prime/prime-files -- %f", desktop.read_text())
        self.assertEqual(self.digest, hashlib.sha256((self.root / "usr/libexec/prime/prime-files").read_bytes()).hexdigest())

    def test_refuse_wrong_digest_and_substrate(self):
        with self.assertRaises(ValueError):
            component.install(self.root, self.bundle, enabled=True, digest="0"*64)
        self.receipt["substrate"] = "ubuntu"
        self.write_receipt()
        with self.assertRaises(ValueError):
            component.install(self.root, self.bundle, enabled=True, digest=self.digest)
        self.assertFalse(self.root.exists())

    def test_refuse_stale_source_revision(self):
        for revision in (
            "212f272cddccda0657285ca41ede1964bc8315f7",
            "cecfb657a96ab53ac0818f2a3c4c323b12fc264c",
            "a0a29496ef0b124d64bfca0d8d787cc7f2ee898b",
        ):
            with self.subTest(revision=revision):
                self.receipt["source_revision"] = revision
                self.write_receipt()
                with self.assertRaises(ValueError):
                    component.install(self.root, self.bundle, enabled=True, digest=self.digest)
                self.assertFalse(self.root.exists())

    def test_refuse_missing_payload(self):
        (self.bundle / "prime-files").unlink()
        with self.assertRaises(ValueError):
            component.install(self.root, self.bundle, enabled=True, digest=self.digest)
        self.assertFalse(self.root.exists())


if __name__ == "__main__":
    unittest.main()
