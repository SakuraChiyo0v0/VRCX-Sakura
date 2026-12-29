"""Single-pass Windows uploader. Run periodically as the logged-in SMB user."""
import hashlib
import json
import logging
import os
import re
import sqlite3
import stat
import sys
import time
import uuid
from logging.handlers import RotatingFileHandler
from pathlib import Path

MONTH = re.compile(r"\d{4}-(?:0[1-9]|1[0-2])", re.ASCII)
IMAGES = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"}


def checked(path, kind):
    info = path.lstat()
    if not kind(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
        raise ValueError("Unexpected file type or link")
    return info


def complete(path, size):
    if size < 12:
        return False
    with path.open("rb") as stream:
        head = stream.read(8)
        stream.seek(-12, 2)
        tail = stream.read()
    ext = path.suffix.lower()
    if ext == ".png":
        return head == b"\x89PNG\r\n\x1a\n" and tail == b"\0\0\0\0IEND\xaeB\x60\x82"
    if ext in (".jpg", ".jpeg"):
        return head.startswith(b"\xff\xd8") and tail.endswith(b"\xff\xd9")
    return True


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def publish(source, root, target, info):
    checked(root, stat.S_ISDIR)
    target.parent.mkdir(exist_ok=True)
    checked(target.parent, stat.S_ISDIR)
    checksum = digest(source)
    # A retry after a lost SMB response may find the complete destination.
    alternate = target.with_name(f"{target.stem[:120]}-{checksum.hex()[:16]}{target.suffix}")
    for candidate in (target, alternate):
        try:
            existing = checked(candidate, stat.S_ISREG)
        except FileNotFoundError:
            break
        if existing.st_size == info.st_size and digest(candidate) == checksum:
            return candidate
    else:
        raise FileExistsError("Both destination names are occupied")

    temp = candidate.with_name(f".vrcx-{uuid.uuid4().hex}.part")
    output = temp.open("xb")
    try:
        with output, source.open("rb") as stream:
            while block := stream.read(1024 * 1024):
                output.write(block)
            output.flush()
            os.fsync(output.fileno())
        if digest(temp) != checksum:
            raise OSError("Transfer verification failed")
        os.utime(temp, ns=(info.st_atime_ns, info.st_mtime_ns))
        current = checked(source, stat.S_ISREG)
        if (current.st_size, current.st_mtime_ns) != (info.st_size, info.st_mtime_ns):
            raise ValueError("Source changed during upload")
        if os.name == "nt":
            os.rename(temp, candidate)  # Windows MoveFile, without REPLACE_EXISTING
        else:
            os.link(temp, candidate)
        return candidate
    finally:
        temp.unlink(missing_ok=True)


def sync(local, nas, db, settle=60):
    checked(local, stat.S_ISDIR)
    db.execute("CREATE TABLE IF NOT EXISTS receipts(path TEXT PRIMARY KEY, size INTEGER, ns INTEGER, target TEXT)")
    sent = failures = 0
    network_errors = 0
    for folder in local.iterdir():
        if not MONTH.fullmatch(folder.name):
            continue
        checked(folder, stat.S_ISDIR)
        for path in folder.iterdir():
            if path.suffix.lower() not in IMAGES:
                continue
            try:
                info = checked(path, stat.S_ISREG)
                key = (str(nas / folder.name / path.name), info.st_size, info.st_mtime_ns)
                if time.time() - info.st_mtime < settle or db.execute(
                    "SELECT 1 FROM receipts WHERE path=? AND size=? AND ns=?", key
                ).fetchone():
                    continue
                if not complete(path, info.st_size):
                    raise ValueError("Incomplete screenshot")
                target = publish(path, nas, Path(key[0]), info)
                after = checked(path, stat.S_ISREG)
                if (after.st_size, after.st_mtime_ns) != key[1:]:
                    raise ValueError("Source changed during upload")
                with db:
                    db.execute("INSERT OR REPLACE INTO receipts VALUES(?,?,?,?)", (*key, str(target)))
                sent += 1
            except (OSError, ValueError) as error:
                logging.warning("pending %s (%s)", path.name, error)
                failures += 1
                if isinstance(error, OSError) and not isinstance(error, FileExistsError):
                    network_errors += 1
                    if network_errors >= 3 or getattr(error, "winerror", None) in (53, 64, 67, 121, 1231):
                        return sent, failures
    return sent, failures


def main(config):
    logging.basicConfig(level=logging.INFO, handlers=[
        RotatingFileHandler(config.with_suffix(".log"), maxBytes=512000, backupCount=2, encoding="utf8")
    ], format="%(asctime)s %(message)s")
    try:
        settings = json.loads(config.read_text("utf-8-sig"))
        local, nas = Path(settings["localRoot"]), Path(settings["nasRoot"])
        if not local.is_absolute() or local.drive.startswith("\\") or not nas.drive.startswith("\\\\"):
            raise ValueError("Expected local drive and UNC destination")
        db = sqlite3.connect(config.with_suffix(".sqlite3"))
        try:
            sent, failures = sync(local, nas, db)
        finally:
            db.close()
        logging.info("published=%d failed=%d", sent, failures)
        return int(bool(failures))
    except Exception:
        logging.exception("Upload postponed")
        return 1


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
