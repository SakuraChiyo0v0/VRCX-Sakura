import json
import os
from pathlib import Path
import sqlite3
import struct
import tempfile
import time
import unittest
from unittest.mock import patch
import zlib

import nas_index
import photo_sync


def chunk(tag, body=b""):
    return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body))


def png(name):
    user = "usr_aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"
    metadata = {"world": {"name": name}, "players": [{"id": user}, {"id": user}, {"id": "invalid"}]}
    description = b"Description\0\0\0\0\0" + json.dumps(metadata).encode()
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">II5B", 1, 1, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"\0\0\0\0")) + chunk(b"iTXt", description) + chunk(b"IEND"))


class Photos(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.local = Path(temp.name) / "local"
        self.nas = Path(temp.name) / "nas"
        self.month = "2026-12"
        self.rel = self.month + "/VRChat_3840x2160_2026-12-01_12-34-56.123.png"
        self.file = self.local / self.rel
        self.dest = self.nas / self.rel
        self.file.parent.mkdir(parents=True)
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.write(png("世界"))

    def write(self, data):
        self.file.write_bytes(data)
        old = time.time() - 120
        os.utime(self.file, (old, old))

    def upload(self):
        return photo_sync.sync(self.local, self.nas, self.db)

    def test_offline_retry_duplicate_and_conflict(self):
        with self.assertLogs(level="WARNING"):
            self.assertEqual(self.upload(), (0, 1))
        self.nas.mkdir()
        self.assertEqual(self.upload(), (1, 0))
        self.assertEqual(self.file.read_bytes(), self.dest.read_bytes())
        self.assertEqual(self.file.stat().st_mtime_ns, self.dest.stat().st_mtime_ns)
        self.assertEqual(self.upload(), (0, 0))
        self.db.execute("DELETE FROM receipts")
        self.assertEqual(self.upload(), (1, 0))
        self.write(png("different"))
        self.assertEqual(self.upload(), (1, 0))
        self.assertEqual(self.dest.read_bytes(), png("世界"))
        self.assertEqual(len(list(self.dest.parent.iterdir())), 2)

    def test_budget_drains_backlog_and_audit_repairs_only_when_requested(self):
        self.nas.mkdir()
        other = self.file.with_name("VRChat_other.png")
        other.write_bytes(png("two"))
        os.utime(other, (time.time()-90,) * 2)
        self.assertEqual(photo_sync.sync(self.local, self.nas, self.db, budget=1), (1, 0))
        self.assertTrue(self.dest.exists())
        self.assertEqual(self.upload(), (1, 0))
        self.dest.unlink()
        with self.assertLogs(level="WARNING"):
            self.assertEqual(photo_sync.audit(self.local, self.nas, self.db)[0], 1)
            self.assertEqual(self.upload(), (0, 0))
            photo_sync.audit(self.local, self.nas, self.db, repair=True)
        self.assertEqual(self.upload(), (1, 0))
        self.assertTrue(self.dest.exists())

    def test_retention_requires_matching_content_and_explicit_opt_in(self):
        self.nas.mkdir()
        os.utime(self.file, (time.time()-86400*9,) * 2)
        self.upload()
        def audit(cleanup):
            return photo_sync.audit(self.local, self.nas, self.db, retain_days=7, cleanup=cleanup)
        self.assertEqual(audit(False), (0, 1, 0))
        data = self.file.read_bytes()
        self.dest.write_bytes(b"x"*len(data))
        with self.assertLogs(level="WARNING"):
            self.assertEqual(audit(True), (1, 0, 0))
        self.assertTrue(self.file.exists())
        self.dest.write_bytes(data)
        self.assertEqual(audit(True), (0, 1, 1))
        self.assertFalse(self.file.exists())
        self.assertEqual(self.dest.read_bytes(), data)

    def test_failed_file_does_not_starve_other_photos(self):
        self.nas.mkdir()
        self.write(b"incomplete")
        other = self.file.with_name("VRChat_next.png")
        other.write_bytes(png("two"))
        os.utime(other, (time.time()-90,) * 2)
        with self.assertLogs(level="WARNING"):
            self.assertEqual(photo_sync.sync(self.local, self.nas, self.db, batch=1), (0, 1))
        self.assertEqual(photo_sync.sync(self.local, self.nas, self.db, batch=1), (1, 0))
        self.assertTrue((self.dest.parent / other.name).exists())

    def test_upload_status_only_contains_counts(self):
        config = self.local / "photo-sync.json"
        photo_sync.write_status(config, 2, 1)
        self.assertEqual(json.loads((self.local / "photo-sync.status.json").read_text()),
                         {"pending": 2, "failed": 1})

    def test_partial_and_unsettled(self):
        self.nas.mkdir()
        self.write(png("partial")[:-12])
        with self.assertLogs(level="WARNING"):
            self.assertEqual(self.upload(), (0, 1))
        self.file.write_bytes(png("fresh"))
        self.assertEqual(self.upload(), (0, 0))
        self.assertFalse(self.dest.exists())

    def test_publication_race(self):
        self.nas.mkdir()
        def race(*args):
            self.dest.write_bytes(b"other")
            raise FileExistsError()
        with patch.object(os, "rename" if os.name == "nt" else "link", race), self.assertLogs(level="WARNING"):
            self.assertEqual(self.upload(), (0, 1))
        self.assertEqual(self.dest.read_bytes(), b"other")
        self.assertEqual(list(self.dest.parent.iterdir()), [self.dest])

    def test_metadata_changed_while_copying(self):
        self.nas.mkdir()
        original = photo_sync.digest
        def edit(path):
            value = original(path)
            if path.suffix == ".part":
                self.write(png("more metadata"))
            return value
        with patch.object(photo_sync, "digest", edit), self.assertLogs(level="WARNING"):
            self.assertEqual(self.upload(), (0, 1))
        self.assertFalse(self.dest.exists())
        self.assertEqual(self.upload(), (1, 0))
        self.assertEqual(self.dest.read_bytes(), self.file.read_bytes())

    def test_index_changes_and_reappearance(self):
        self.nas.mkdir()
        self.upload()
        missing = {self.rel}
        rows, pending = nas_index.collect(self.nas, [self.month], {}, missing)
        self.assertFalse(pending)
        self.assertFalse(missing)
        self.assertEqual(rows[0]["world_name"], "世界")
        self.assertEqual(len(rows[0]["player_ids"]), 1)
        self.assertEqual(rows[0]["width"], 1)
        known = {self.rel: [rows[0]["bytes"], rows[0]["modified_ms"]]}
        with patch.object(nas_index, "record", side_effect=AssertionError):
            self.assertEqual(nas_index.collect(self.nas, [self.month], known, missing), ([], False))
        self.dest.rename(self.dest.with_suffix(".part"))
        nas_index.collect(self.nas, [self.month], known, missing)
        self.assertEqual(missing, {self.rel})

    def test_incomplete_scan_does_not_advance(self):
        self.file.write_bytes(png("just written"))
        rows, pending = nas_index.collect(self.local, [self.month], {}, set())
        self.assertTrue(pending)
        self.assertFalse(rows)
        with self.assertRaises(ValueError):
            nas_index.folders(self.file.parent)


if __name__ == "__main__":
    unittest.main()
