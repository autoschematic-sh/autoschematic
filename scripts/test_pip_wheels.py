"""Check the platform tags on both the wheel filename and its metadata."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from zipfile import ZipFile


BUILD = Path(__file__).with_name("build_pip_wheels.sh").resolve()


class WheelTags(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "VERSION").write_text("1.2.3")
        # Use small fixtures in place of two cross-compiled executables.
        reader = self.root / "readelf"
        reader.write_text('#!/bin/sh\ncat "$3"\n')
        reader.chmod(0o755)

    def build(self, cli, lsp, arch="x86_64"):
        for name, version in (("cli", cli), ("cli-lsp", lsp)):
            info = "Name: GLIBC_2.39  Flags: WEAK  Version: 5\n"
            if version:
                info += f"Name: GLIBC_{version}  Flags: none  Version: 6\n"
            (self.root / name).write_text(info)
        subprocess.run(
            ["bash", BUILD, f"{arch}-unknown-linux-gnu", "cli"],
            cwd=self.root,
            env={**os.environ, "PATH": f"{self.root}:{os.environ['PATH']}", "TMPDIR": str(self.root)},
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
        )

    def check_tag(self, platform):
        tag = f"py3-none-{platform}"
        with ZipFile(self.root / f"dist/autoschematic-1.2.3-{tag}.whl") as wheel:
            metadata = wheel.read("autoschematic-1.2.3.dist-info/WHEEL").decode()
            self.assertIn(f"Tag: {tag}", metadata.splitlines())

    def test_higher_requirement_from_either_binary(self):
        self.build("2.38", "2.34")
        self.check_tag("manylinux_2_38_x86_64")
        self.build("2.9", "2.30", "aarch64")
        self.check_tag("manylinux_2_30_aarch64")

    def test_legacy_alias(self):
        self.build("2.2.5", "2.17")
        self.check_tag("manylinux_2_17_x86_64.manylinux2014_x86_64")

    def test_unknown_requirement_fails_closed(self):
        with self.assertRaises(subprocess.CalledProcessError):
            self.build("2.38", None)
        self.assertFalse((self.root / "dist").exists())


if __name__ == "__main__":
    unittest.main()
