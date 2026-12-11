import os
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

helper = runpy.run_path(sys.argv.pop(1))
inspect, trash_file = helper["inspect"], helper["trash_file"]
restore_backup = helper["restore_backup"]


class TrashTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(temp.name)
        subprocess.run(["git", "init", "-q"], check=True)
        Path("tracked").mkdir()
        self.path = Path("tracked/file")
        self.path.write_text("confirmed")
        self.parts = [b"tracked", b"file"]
        self.expected = inspect(self.parts)
        self.trash = Path(".git/gitui-trash")

    def move(self, hook):
        rename = os.rename

        def rename_with_hook(name, dest, **args):
            hook(rename, name, dest, args)

        with patch.object(os, "rename", rename_with_hook):
            with self.assertRaisesRegex(OSError, "File changed"):
                trash_file(self.parts, b"tracked/file", self.expected)

    def replace(self, rename, name, dest, args):
        Path("tracked/edit").write_text("later edit")
        os.replace("tracked/edit", self.path)
        rename(name, dest, **args)

    def test_replacement_after_validation_is_restored(self):
        self.move(self.replace)
        self.assertEqual(self.path.read_text(), "later edit")
        self.assertEqual(list(self.trash.iterdir()), [])

    def test_rollback_cannot_overwrite_a_new_save(self):
        def replace_twice(*args):
            self.replace(*args)
            self.path.write_text("latest edit")

        self.move(replace_twice)
        self.assertEqual(self.path.read_text(), "latest edit")
        (backup,) = self.trash.glob("*/file")
        self.assertEqual(backup.read_text(), "later edit")

    def test_restore_symlink_preserves_the_link_and_refuses_collisions(self):
        self.path.unlink()
        self.path.symlink_to("unresolved")
        path = b"tracked/file"
        trash_file(self.parts, path, inspect(self.parts))
        (item,) = self.trash.iterdir()
        name = os.fsencode(item.name)

        self.path.write_text("do not overwrite")
        with self.assertRaisesRegex(OSError, "Destination already exists"):
            restore_backup(name, path)
        self.assertEqual(self.path.read_text(), "do not overwrite")
        self.path.unlink()
        restore_backup(name, path)
        self.assertEqual(os.readlink(self.path), "unresolved")
        self.assertEqual(list(self.trash.iterdir()), [])

    def test_restore_refuses_symlink_parent(self):
        path = b"tracked/file"
        trash_file(self.parts, path, self.expected)
        (item,) = self.trash.iterdir()
        self.path.parent.rmdir()
        Path("other").mkdir()
        self.path.parent.symlink_to("other")
        with self.assertRaises(OSError):
            restore_backup(os.fsencode(item.name), path)
        self.assertFalse(Path("other/file").exists())
        self.assertEqual((item / "file").read_text(), "confirmed")

    def test_parent_swap_does_not_follow_the_new_symlink(self):
        Path("other").mkdir()
        Path("other/file").write_text("outside")

        def swap(rename, name, dest, args):
            os.replace("tracked", "original")
            os.symlink("other", "tracked")
            rename(name, dest, **args)

        self.move(swap)
        self.assertEqual(Path("other/file").read_text(), "outside")
        self.assertEqual(Path("original/file").read_text(), "confirmed")


if __name__ == "__main__":
    unittest.main()
