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


def audit(local, nas, db, *, repair=False, retain_days=0, cleanup=False, limit=4):
    """Round-robin receipt checks. Never trust a stored destination outside its month."""
    db.execute("CREATE TABLE IF NOT EXISTS audit_cursor(id INTEGER PRIMARY KEY, last_path TEXT)")
    start = db.execute("SELECT last_path FROM audit_cursor WHERE id=1").fetchone()
    rows = db.execute("SELECT path,size,ns,target FROM receipts WHERE path>? ORDER BY path LIMIT ?",
                      (start[0] if start else "", limit)).fetchall()
    failures = eligible = removed = 0
    for name, size, ns, dest in rows:
        path, target = Path(name), Path(dest)
        if path.parent.parent != nas or not MONTH.fullmatch(path.parent.name):
            continue
        source = local / path.parent.name / path.name
        try:
            if target.parent != path.parent or target.suffix.lower() not in IMAGES:
                raise ValueError("Unexpected receipt target")
            checked(local, stat.S_ISDIR)
            try:
                checked(source.parent, stat.S_ISDIR)
                info = checked(source, stat.S_ISREG)
            except FileNotFoundError:
                continue  # local retention never propagates to the archive
            if (info.st_size, info.st_mtime_ns) != (size, ns):
                continue
            checked(nas, stat.S_ISDIR)
            try:
                checked(target.parent, stat.S_ISDIR)
                remote = checked(target, stat.S_ISREG)
            except FileNotFoundError:
                if repair:
                    db.execute("DELETE FROM receipts WHERE path=?", (name,))
                raise
            if remote.st_size != size:
                raise ValueError("Archive size changed")
            if not retain_days or time.time() - info.st_mtime < retain_days * 86400:
                continue
            # Conflicting filenames and manually edited archive entries need review.
            if target != path or not path.name.startswith("VRChat_"):
                continue
            if digest(source) != digest(target):
                raise ValueError("Archive content changed")
            for item, before in ((source, info), (target, remote)):
                after = checked(item, stat.S_ISREG)
                if not os.path.samestat(before, after) or (after.st_size, after.st_mtime_ns) != (
                        before.st_size, before.st_mtime_ns):
                    raise ValueError("Changed during verification")
            eligible += 1
            if cleanup:
                source.unlink()
                removed += 1
        except (ValueError, OSError) as error:
            logging.warning("audit %s (%s)", path.name, error)
            failures += 1
    with db:
        db.execute("INSERT OR REPLACE INTO audit_cursor VALUES(1,?)",
                   (rows[-1][0] if len(rows) == limit else "",))
    return failures, eligible, removed


def sync(local, nas, db, settle=60, *, batch=6, budget=64 << 20, stats=None):
    checked(local, stat.S_ISDIR)
    db.execute("CREATE TABLE IF NOT EXISTS receipts(path TEXT PRIMARY KEY, size INTEGER, ns INTEGER, target TEXT)")
    sent = failures = 0
    network_errors = 0
    used = attempts = 0
    # The active month is scanned every run. Rotate one older month per run.
    months = sorted(p for p in local.iterdir() if MONTH.fullmatch(p.name))
    current = local / time.strftime("%Y-%m")
    history = [p for p in months if p != current]
    folders = [current] if current in months else []
    if history:
        with db:
            db.execute("CREATE TABLE IF NOT EXISTS rotation(id INTEGER PRIMARY KEY, turn INTEGER)")
            db.execute("INSERT INTO rotation VALUES(1,0) ON CONFLICT(id) DO UPDATE SET turn=turn+1")
            turn = db.execute("SELECT turn FROM rotation").fetchone()[0]
        folders.append(history[turn % len(history)])
    pending = []
    for folder in folders:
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
                pending.append((info.st_mtime_ns, path, info, key))
            except (OSError, ValueError) as error:
                logging.warning("scan %s (%s)", path.name, error)
                failures += 1
    if stats is not None:
        stats["queued"] = len(pending)
    # A permanently damaged file must not block later captures.
    db.execute("CREATE TABLE IF NOT EXISTS attempts(path TEXT PRIMARY KEY, tried REAL)")
    tried = dict(db.execute("SELECT path,tried FROM attempts"))
    pending.sort(key=lambda item: (tried.get(item[3][0], 0), item[0]))
    for _, path, info, key in pending:
        if attempts >= batch or (attempts and used + info.st_size > budget):
            break
        attempts += 1
        used += info.st_size
        try:
            if not complete(path, info.st_size):
                raise ValueError("Incomplete screenshot")
            target = publish(path, nas, Path(key[0]), info)
            after = checked(path, stat.S_ISREG)
            if (after.st_size, after.st_mtime_ns) != key[1:]:
                raise ValueError("Source changed during upload")
            with db:
                db.execute("DELETE FROM attempts WHERE path=?", (key[0],))
                db.execute("INSERT OR REPLACE INTO receipts VALUES(?,?,?,?)", (*key, str(target)))
            sent += 1
        except (OSError, ValueError) as error:
            with db:
                db.execute("INSERT OR REPLACE INTO attempts VALUES(?,?)", (key[0], time.time()))
            logging.warning("pending %s (%s)", path.name, error)
            failures += 1
            if isinstance(error, OSError) and not isinstance(error, FileExistsError):
                network_errors += 1
                if network_errors >= 3 or getattr(error, "winerror", None) in (53, 64, 67, 121, 1231):
                    break
    return sent, failures


def write_status(config, pending, failed):
    target = config.with_suffix(".status.json")
    temp = target.with_suffix(".tmp")
    temp.write_text(json.dumps({"pending": pending, "failed": failed}), encoding="utf8")
    os.replace(temp, target)


def main(config):
    logging.basicConfig(level=logging.INFO, handlers=[
        RotatingFileHandler(config.with_suffix(".log"), maxBytes=512000, backupCount=2, encoding="utf8")
    ], format="%(asctime)s %(message)s")
    try:
        settings = json.loads(config.read_text("utf-8-sig"))
        local, nas = Path(settings["localRoot"]), Path(settings["nasRoot"])
        if not local.is_absolute() or local.drive.startswith("\\") or not nas.drive.startswith("\\\\"):
            raise ValueError("Expected local drive and UNC destination")
        days = settings.get("retainDays", 0)
        if type(days) is not int or days < 0:
            raise ValueError("retainDays must be a non-negative integer")
        stats = {}
        started = time.monotonic()
        db = sqlite3.connect(config.with_suffix(".sqlite3"))
        try:
            sent, failures = sync(local, nas, db, stats=stats)
            audit_errors = eligible = removed = 0
            if not failures and not stats["queued"]:
                audit_errors, eligible, removed = audit(
                    local, nas, db, repair=settings.get("repairMissing") is True,
                    retain_days=days, cleanup=settings.get("cleanupVerified") is True)
                failures += audit_errors
        finally:
            db.close()
        write_status(config, stats["queued"] - sent, failures)
        logging.info("published=%d failed=%d pending=%d eligible=%d removed=%d elapsed_ms=%d",
                     sent, failures, stats["queued"] - sent, eligible, removed,
                     (time.monotonic() - started) * 1000)
        return int(bool(failures))
    except Exception:
        logging.exception("Upload postponed")
        write_status(config, 0, 1)
        return 1


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
