"""Exercise the Windows access-denied window without timing-dependent sleeps."""
import errno
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import call, patch

from natural_shaping import storage, WorkflowError


def denied(winerror=None, kind=errno.EACCES):
    error = PermissionError(kind, "injected read failure")
    error.winerror = winerror
    return error


class ImmutableReadTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "master.png"
        self.data = b"winner"
        self.sha = storage.digest(self.data)
        self.path.write_bytes(self.data)
        # Do not change os.name globally. Path must retain its host platform.
        self.platform = self.enterContext(patch.object(storage, "os", wraps=os))
        self.platform.name = "nt"
        self.wait = self.enterContext(patch.object(storage, "sleep"))

    def save(self):
        storage.write_immutable_atomic(self.path, self.data)

    def assert_intact(self):
        self.assertEqual(self.path.read_bytes(), self.data)
        self.assertEqual(list(self.path.parent.iterdir()), [self.path])

    def test_winning_rename_is_not_repeated(self):
        self.path.unlink()

        def win(temporary, dest):
            self.assertEqual(temporary.read_bytes(), self.data)
            dest.write_bytes(self.data)
            raise FileExistsError(dest)

        with patch.object(storage, "_publish_asset_no_replace", side_effect=win) as publish, \
                patch.object(storage, "file_digest", side_effect=[denied(32), self.sha]) as read:
            self.save()
        publish.assert_called_once()
        self.assertEqual(read.call_count, 2)
        self.wait.assert_called_once_with(0.002)
        self.assert_intact()

    def test_locked_metadata_is_rechecked(self):
        entry = self.path.lstat()
        with patch.object(Path, "lstat", side_effect=[denied(5), entry]) as ls:
            self.save()
        self.assertEqual(ls.call_count, 2)
        self.wait.assert_called_once_with(0.002)
        self.assert_intact()

    def test_persistent_denial_is_bounded(self):
        with patch.object(storage, "file_digest", side_effect=denied(33)) as read:
            with self.assertRaises(PermissionError):
                self.save()
        self.assertEqual(read.call_count, 4)
        self.assertEqual(self.wait.call_args_list, [call(0.002), call(0.006), call(0.018)])
        self.assert_intact()

    def test_non_windows_and_unrelated_errors_do_not_wait(self):
        for platform, error in (("posix", denied()), ("nt", denied(87)), ("nt", denied(kind=errno.EPERM))):
            with self.subTest(platform=platform, error=error):
                self.platform.name = platform
                with patch.object(storage, "file_digest", side_effect=error) as read:
                    with self.assertRaises(PermissionError):
                        self.save()
                read.assert_called_once()
        self.wait.assert_not_called()
        self.assert_intact()

    def test_changed_digest_after_delay_still_fails(self):
        with patch.object(storage, "file_digest", side_effect=[denied(), "0"*64]):
            with self.assertRaises(WorkflowError) as failure:
                self.save()
        self.assertEqual(failure.exception.code, "integrity_error")
        self.assert_intact()

    def test_replaced_or_removed_entry_never_triggers_a_write(self):
        entry = self.path.lstat()
        reparse = SimpleNamespace(st_mode=entry.st_mode, st_file_attributes=0x400)
        for replacement in (reparse, FileNotFoundError()):
            with self.subTest(replacement=replacement), \
                    patch.object(Path, "lstat", side_effect=[entry, replacement]), \
                    patch.object(storage, "file_digest", side_effect=denied()) as read, \
                    patch.object(storage, "_publish_asset_no_replace") as publish:
                with self.assertRaises(WorkflowError) as failure:
                    self.save()
                self.assertEqual(failure.exception.code, "integrity_error")
                publish.assert_not_called()
                read.assert_called_once()
        self.assert_intact()
